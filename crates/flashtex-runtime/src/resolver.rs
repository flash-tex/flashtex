//! File lookup (DESIGN.md §4.4).
//!
//! `tex.web` opens files through a system-dependent `name_of_file`, and its
//! only notion of a search path is the device prefixes of §§514-520
//! (`TeXinputs:`, `TeXfonts:`, `TeXformats:`). This module is what replaces
//! them. The decision record is docs/evidence/file-resolver-2026-09-29/:
//! TeX Live's own kpathsea is linked (feature `kpathsea`, the default) rather
//! than reimplemented, because it *is* the reference for "identical results to
//! kpsewhich" and nothing we could write would be measurably faster.
//!
//! Resolvers are chosen once per process by [`default_resolver`]:
//!
//! | `FLASHTEX_RESOLVER` | resolver |
//! |---|---|
//! | `cwd` | [`CwdResolver`]: working directory, then `FLASHTEX_*` path variables |
//! | `bundle` | the fetched bundle `FLASHTEX_BUNDLE_DIGEST` (src/bundle/: `FLASHTEX_BUNDLE_URL`, `FLASHTEX_BUNDLE_OFFLINE`), else kpathsea over the flat directory in `FLASHTEX_BUNDLE` |
//! | `kpathsea-self` | kpathsea set up from this program's own path, as web2c sets it up from `argv[0]`: texmf.cnf comes from `TEXMFCNF` (pdfTeX's regression tests, `scripts/pdftex-regression.sh`) |
//! | unset or `kpathsea` | kpathsea over the TeX Live found by [`discover_texlive`], else the fetched bundle if `FLASHTEX_BUNDLE_DIGEST` is set, else `cwd` |
//!
//! kpathsea keeps its configuration in the process environment
//! (`kpathsea_xputenv` is `putenv`), so there is one resolver per process.

use std::path::{Path, PathBuf};

/// The kinds of file the engine asks for. The names are kpathsea's format
/// names, as `kpsewhich --help-formats` prints them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    Tex,
    Tfm,
    Fmt,
    Type1,
    Enc,
    Map,
    Vf,
    Bib,
    Bst,
    Cnf,
    Pk,
    /// `web2c files`: TCX files and the like.
    Web2c,
    /// `misc fonts`: pdfTeX's `.pgc` Type 3 glyph files.
    MiscFonts,
    /// `truetype fonts`.
    TrueType,
    /// `opentype fonts`.
    OpenType,
    /// `subfont definition files` (`.sfd`).
    Sfd,
    /// `ist`: makeindex style files (`INDEXSTYLE`), for makeindex run
    /// in-process (crates/makeindex).
    Ist,
    /// `graphic/figure` (`kpse_pict_format`): the XeTeX-derived engine's
    /// `\\XeTeXpicfile` and `\\XeTeXpdffile` (crates/flashtex-xetex).
    Pict,
    /// `cmap files` (`CMAPFONTS`): PostScript CMaps, for xdvipdfmx's
    /// `pdf:tounicode` special (crates/flashtex-xetex).
    Cmap,
    /// `PostScript header` (`kpse_tex_ps_header_format`): dvips's
    /// `header=` files, for xdvipdfmx's PSTricks support
    /// (crates/flashtex-xetex).
    PsHeader,
    /// `afm` (`AFMFONTS`): the metrics of a Type 1 font XeTeX sets as a
    /// native font, for its kerns (crates/flashtex-xetex).
    Afm,
}

impl Format {
    pub fn kpse_name(self) -> &'static str {
        match self {
            Format::Tex => "tex",
            Format::Tfm => "tfm",
            Format::Fmt => "fmt",
            Format::Type1 => "type1 fonts",
            Format::Enc => "enc files",
            Format::Map => "map",
            Format::Vf => "vf",
            Format::Bib => "bib",
            Format::Bst => "bst",
            Format::Cnf => "cnf",
            Format::Pk => "pk",
            Format::Web2c => "web2c files",
            Format::MiscFonts => "misc fonts",
            Format::TrueType => "truetype fonts",
            Format::OpenType => "opentype fonts",
            Format::Sfd => "subfont definition files",
            Format::Ist => "ist",
            Format::Pict => "graphic/figure",
            Format::Cmap => "cmap files",
            Format::PsHeader => "PostScript header",
            Format::Afm => "afm",
        }
    }

    pub fn all() -> &'static [Format] {
        &[
            Format::Tex,
            Format::Tfm,
            Format::Fmt,
            Format::Type1,
            Format::Enc,
            Format::Map,
            Format::Vf,
            Format::Bib,
            Format::Bst,
            Format::Cnf,
            Format::Pk,
            Format::Web2c,
            Format::MiscFonts,
            Format::TrueType,
            Format::OpenType,
            Format::Sfd,
            Format::Ist,
            Format::Pict,
            Format::Cmap,
            Format::PsHeader,
            Format::Afm,
        ]
    }

    pub fn from_kpse_name(s: &str) -> Option<Format> {
        Format::all().iter().copied().find(|f| f.kpse_name() == s)
    }
}

/// Finds input files. The contract is `kpsewhich -format=FORMAT NAME`:
/// the path of an existing file, or `None`; never creates anything.
pub trait FileResolver: Send {
    fn find(&mut self, name: &str, format: Format) -> Option<PathBuf>;
    /// `kpse_find_file(name, format, must_exist)` as web2c's `open_input`
    /// calls it: with `must_exist`, kpathsea also searches the disk beyond
    /// `ls-R` and may run an mktex script (`mktextfm`). The flag says
    /// whether a script ran: it made the file, or it made nothing and
    /// kpathsea noted the name in `missfont.log`. A file made is an
    /// external effect a later run cannot skip (no memo, no proof, a
    /// barrier); nothing made is an input like any lookup that finds
    /// nothing, for a TFM whose script's own lookups `lookup_dirs` lists.
    fn find_ex(
        &mut self,
        name: &str,
        format: Format,
        _must_exist: bool,
    ) -> (Option<PathBuf>, bool) {
        (self.find(name, format), false)
    }
    /// What `find_ex(name, format, must_exist)` finds now, for a check that
    /// an earlier lookup still finds the same: as `find_ex`, except that a
    /// script known to make nothing is not run again (kpathsea's TFM
    /// lookup finds nothing, and neither do the lookups of the sources
    /// mktextfm would make it from, `lookup_dirs`). Running it would cost
    /// seconds per check, and its note in `missfont.log`, made outside any
    /// run, is a change to an output file by another program.
    fn find_again(&mut self, name: &str, format: Format, must_exist: bool) -> Option<PathBuf> {
        self.find_ex(name, format, must_exist).0
    }
    /// The lookup of `find_ex(name, format, must_exist)` on the search path
    /// `raw` (a `texmf.cnf` value, unexpanded; `None` for kpathsea's
    /// compile-time path) in place of the format's own, with no mktex script
    /// and nothing remembered: what a process whose environment does not
    /// override that path finds (`formats::PATH_ENVS`). `None`: this
    /// resolver cannot search another path.
    fn find_on_path(
        &mut self,
        _name: &str,
        _format: Format,
        _must_exist: bool,
        _raw: Option<&str>,
    ) -> Option<Option<PathBuf>> {
        None
    }
    /// `var`'s value in the `texmf.cnf` files alone, unexpanded
    /// (`VAR.progname` before `VAR`), whatever the environment says.
    fn cnf_value(&mut self, _var: &str) -> Option<String> {
        None
    }
    /// `kpsewhich -all NAME`: every match in search order (fmtutil reads
    /// every `fmtutil.cnf` this way). By default, the one `find` returns.
    fn find_all(&mut self, name: &str, format: Format) -> Vec<PathBuf> {
        self.find(name, format).into_iter().collect()
    }
    /// One line for logs and error messages.
    fn describe(&self) -> String;
    /// A texmf.cnf variable, expanded (`kpsewhich -var-value`), for the
    /// few settings the engine itself reads (`log_openout`). None where
    /// there is no texmf.cnf.
    fn config_var(&mut self, _var: &str) -> Option<String> {
        None
    }
    /// [`FileResolver::config_var`] as program `prog` sees it
    /// (`VAR.prog` before `VAR`), for a tool run in-process: bibtex's
    /// `max_strings.bibtex`. None where there is no texmf.cnf.
    fn config_var_for(&mut self, _var: &str, _prog: &str) -> Option<String> {
        None
    }
    /// kpathsea's `kpse_in_name_ok` (`write` false) or `kpse_out_name_ok`
    /// (`write` true): may the file be opened, under texmf.cnf's
    /// `openin_any` and `openout_any`? Without texmf.cnf, yes.
    fn name_ok(&mut self, _name: &str, _write: bool) -> bool {
        true
    }
    /// [`FileResolver::name_ok`], with kpathsea's message on a refusal
    /// naming `invocation` (the engine's `argv[0]` as given), as a web2c
    /// program's own kpathsea instance names it: `/path/pdftex: Not writing
    /// to ../x.tex (openout_any = p; no extended check).`
    fn name_ok_as(&mut self, name: &str, write: bool, _invocation: &str) -> bool {
        self.name_ok(name, write)
    }
    /// [`FileResolver::name_ok`] without kpathsea's message on a refusal
    /// (`kpse_out_name_ok_silent`), for a caller that reports it under
    /// another program's name.
    fn name_ok_silent(&mut self, name: &str, write: bool) -> bool {
        self.name_ok(name, write)
    }
    /// pdftex.web's `kpse_init_prog(prefix, dpi, mode, nil)` and
    /// `kpse_set_program_enabled(kpse_pk_format, 1, kpse_src_compile)`, at
    /// the start of PDF output: the resolution and mode mktexpk makes
    /// bitmap fonts at. Nothing where there is no kpathsea.
    fn init_pk(&mut self, _prefix: &str, _dpi: u32, _mode: Option<&[u8]>) {}
    /// kpathsea's `kpse_make_tex_discard_errors`, which tex.ch [49.1265]
    /// sets in `\batchmode` and clears in the other modes: an mktex script
    /// (`mktextfm`) then runs with its error output discarded. Nothing
    /// where there is no kpathsea.
    fn set_make_tex_discard_errors(&mut self, _discard: bool) {}
    /// A compile starts: what web2c's process exit did at the end of the
    /// last one (kpathsea's `missfont.log` closed, to be opened again in
    /// this compile's output directory). Nothing where there is no
    /// kpathsea.
    fn run_starts(&mut self) {}
    /// What kpathsea appended to `missfont.log` since the last call: a
    /// line for each mktex script that made nothing (tex-make.c's
    /// `misstex`). `None`: a note was made that could not be read back.
    fn missfont_notes(&mut self) -> Option<Vec<u8>> {
        Some(Vec::new())
    }
    /// The run ends, having noted `notes` in `missfont.log`, those of the
    /// lookups before the checkpoint it went on from included: the log
    /// ends in them in place of what this run appended to it (as a run
    /// from scratch, which notes every failed script again). False: the
    /// log could not be put right.
    fn settle_missfont(&mut self, _notes: &[u8]) -> bool {
        true
    }
    /// A run starts (each pass; not a stopped run that goes on): what the
    /// last run that ended noted in `missfont.log` is the file's now.
    fn missfont_run(&mut self) {}
    /// writet3.c's `kpse_find_pk(name, dpi, &font_ret)`: the PK file of
    /// font `name` at `dpi` (or an alias or a fallback resolution), which
    /// mktexpk may make if `make` (and kpathsea's settings allow it). None
    /// where there is no kpathsea.
    fn find_pk(&mut self, _name: &str, _dpi: u32, _make: bool) -> Option<PkGlyph> {
        None
    }
    /// What `found`, the answer to looking `name` up (`find`, or `find_ex`
    /// with `must_exist`), depends on outside this process's own kpathsea
    /// state (texmf.cnf, the ls-R databases, the `//` expansions it keeps):
    /// the directories it searched on disk (#1562). `Err(why)` where that
    /// is not known; the lookup must then be made again to know its answer.
    /// By default not known.
    fn lookup_dirs(
        &mut self,
        _name: &str,
        _format: Format,
        _must_exist: Option<bool>,
        _found: Option<&Path>,
    ) -> Result<LookupDirs, &'static str> {
        Err("the resolver does not say")
    }
    /// See what changed on disk since the last call where the resolver
    /// caches what it read there (kpathsea's `//` expansions of the
    /// directories no ls-R covers), and forget what is stale, so that the
    /// next lookups search the disk as a fresh process would. Called at the
    /// start of every compile (`system::refresh_disk_dirs`) and before the
    /// format cache's check. By default nothing is cached.
    fn refresh_disk_dirs(&mut self) {}
    /// From `true` to `false`, a span in which the resolver's lookup memo
    /// makes no entry for a new lookup, only notes its key: a compile from
    /// the format (`incr::Session::cold`), whose lookups are nearly all
    /// new and whose repeats are cheap for kpathsea, and on whose path to
    /// the first page the memo's proofs cost more than they save. At
    /// `false` each key noted is looked up again and remembered as a miss
    /// then would be (`Memo`, "Deferred"). By default nothing is memoized.
    fn defer_memo(&mut self, _on: bool) {}
    /// The lookup memo off for the rest of the process: a process that
    /// runs the engine once (the command line's engine, each pass of an
    /// export) has no later compile for an entry to serve, and making one
    /// lists every directory the lookup searched. Every answer is then
    /// kpathsea's own, which is all an entry ever stands for.
    fn memo_off(&mut self) {}
}

/// The directories a lookup's answer depends on (`FileResolver::lookup_dirs`).
/// While each has the same listing, no entry kpathsea passed over in them
/// becomes readable, and the answer stays a readable file, the lookup finds
/// the same.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LookupDirs {
    /// The names kpathsea tries in each directory: the name's last
    /// component as is and with the format's suffixes.
    pub tries: Vec<String>,
    /// The directories searched, in order, whose entries under `tries`
    /// decide the answer. `system::note_lookup` lists each for entries
    /// kpathsea passes over (a dangling link, an unreadable file), which
    /// can become readable while the listing stays the same.
    pub listed: Vec<String>,
    /// Directories whose listing decides the answer but holds no entry
    /// under `tries`: the deepest existing directory on the way to a
    /// directory searched that does not exist (`D/sub` for `sub/name`).
    pub above: Vec<String>,
    /// Directories an ls-R database lists under a name kpathsea tries
    /// (`tex/latex/xkeyval/` as `xkeyval`): passed over, they decide the
    /// answer while none becomes a readable file, which no listing the
    /// lookup watches shows (`system::note_lookup` watches each as a
    /// `DEP_READABLE` entry).
    pub db_dirs: Vec<String>,
}

impl LookupDirs {
    /// `dir`, searched for the name's last component: listed if it is a
    /// directory, else its deepest existing ancestor goes `above`. `Err`
    /// if the first missing component is there but not a directory (a
    /// file, or a dangling link, which can become one with no listing
    /// changing).
    pub fn add(&mut self, dir: &str) -> Result<(), &'static str> {
        let p = Path::new(dir);
        let known = p.is_absolute() && known_dir(dir);
        if known || p.is_dir() {
            if !known && p.is_absolute() {
                KNOWN_DIRS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(Default::default)
                    .insert(dir.to_string());
            }
            if !self.listed.iter().any(|d| d == dir) {
                self.listed.push(dir.to_string());
            }
            return Ok(());
        }
        let mut below = p;
        while let Some(a) = below.parent() {
            let a = if a.as_os_str().is_empty() {
                Path::new(".")
            } else {
                a
            };
            if a.is_dir() {
                if std::fs::symlink_metadata(below).is_ok() {
                    return Err("a directory searched is there but is not a directory");
                }
                let a = a.to_string_lossy().into_owned();
                if !self.above.contains(&a) {
                    self.above.push(a);
                }
                return Ok(());
            }
            below = a;
        }
        Err("no directory on the way to one searched exists")
    }
}

/// Directories [`LookupDirs::add`] found to be directories (a stat per
/// directory of a `//` subtree per lookup otherwise: 60 for every TFM name
/// on a Mac with mktextfm's `TEXMFVAR`). Only "is a directory" is kept: one
/// that has gone since is still `listed`, where it cannot be listed, and
/// every user of `listed` takes that as a dependency not known
/// (`system::note_lookup_dirs`, `lookupproof`); one that was not a
/// directory is looked at again each time, since one appearing moves the
/// dependency from its parent (`above`) to it. Absolute names only (a
/// relative one is another directory in another working directory).
static KNOWN_DIRS: std::sync::Mutex<Option<std::collections::HashSet<String>>> =
    std::sync::Mutex::new(None);

fn known_dir(dir: &str) -> bool {
    KNOWN_DIRS
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|k| k.contains(dir))
}

/// What `kpse_find_pk` found: the file, `font_ret.name` and `font_ret.dpi`
/// (the font and resolution the file is for), and whether mktexpk made it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PkGlyph {
    pub path: PathBuf,
    pub name: Vec<u8>,
    pub dpi: u32,
    pub made: bool,
}

// ---------------------------------------------------------------------------

/// `tex.web`'s own behaviour: the name as given, relative to the working
/// directory, then each directory of a colon-separated variable for the format
/// (`FLASHTEX_INPUTS`, `FLASHTEX_TFM_PATH`, `FLASHTEX_FORMATS`). The trip test
/// uses this: tripman.tex defines it on files in the current area.
///
/// A name kpathsea takes as absolute or explicitly relative (`/`, `./`,
/// `../`, and on Windows also `\`, `.\`, `..\`, `X:`; see
/// `kpse_absolute_p`) is opened as given, never along the path variable.
/// With `dot` set, any other name found in the working directory comes back
/// as `./name` (`./sub/name` for `sub/name`), which is what kpathsea returns
/// for a search path of `.` (the e-trip test's texmf.cnf), and so what
/// pdfTeX's log shows.
#[derive(Default)]
pub struct CwdResolver {
    pub dot: bool,
}

impl FileResolver for CwdResolver {
    fn find(&mut self, name: &str, format: Format) -> Option<PathBuf> {
        // kpathsea's suffix rule for TeX input: `name.tex` first, then
        // `name` (web2c's `\input` and `\openin` do not add `.tex`).
        if format == Format::Tex && !name.ends_with(".tex") {
            if let Some(p) = self.find_one(&format!("{name}.tex"), format) {
                return Some(p);
            }
        }
        // The same rule for bibtex's `.bib` and `.bst` (crate::bibtex).
        for (f, suffix) in [(Format::Bib, ".bib"), (Format::Bst, ".bst")] {
            if format == f && !name.ends_with(suffix) {
                if let Some(p) = self.find_one(&format!("{name}{suffix}"), format) {
                    return Some(p);
                }
            }
        }
        // TFM files, which tex.ch packs without `.tfm` (tex.ch [30.563]:
        // "kpse_find_file will append the .tfm"): kpathsea's TFM format is
        // suffix-only (`suffix_search_only`), so a name not ending in `.tfm`
        // is looked for as `name.tfm` and never as given. A file `zzbare` is
        // not the font `zzbare`, in any directory (`kpsewhich -format=tfm
        // zzbare` finds nothing; pdfTeX's `\font` gives nullfont).
        if format == Format::Tfm && !name.ends_with(".tfm") {
            return self.find_one(&format!("{name}.tfm"), format);
        }
        self.find_one(name, format)
    }
    fn describe(&self) -> String {
        "working directory (CwdResolver)".into()
    }
}

impl CwdResolver {
    fn find_one(&self, name: &str, format: Format) -> Option<PathBuf> {
        // (a name that is not UTF-8 by its bytes: `os::name_from_bytes`)
        let p = crate::os::name_path(name);
        // kpathsea opens a name that is absolute or explicitly relative
        // (`kpse_absolute_p`: `/x`, `./x`, `../x`; on Windows also `\x`,
        // `.\x`, `..\x`, `C:x`) as given and never along the path; it
        // searches any other name along the path, so one found through `.`
        // is `./name`, also `./sub/name`, written with `/` on every OS
        // (DIR_SEP_STRING is `/` on Windows too), not `Path::join`'s `.\NAME`.
        let as_given = kpse_absolute(name);
        if p.is_file() {
            if self.dot && !as_given {
                return Some(crate::os::name_path(&format!("./{name}")).into_owned());
            }
            return Some(p.into_owned());
        }
        if as_given {
            return None;
        }
        let var = match format {
            Format::Tfm => "FLASHTEX_TFM_PATH",
            Format::Fmt => "FLASHTEX_FORMATS",
            _ => "FLASHTEX_INPUTS",
        };
        let path = std::env::var(var).ok()?;
        // kpathsea's ENV_SEP: `;` on Windows, where `:` follows a drive.
        path.split(if cfg!(windows) { ';' } else { ':' })
            .filter(|d| !d.is_empty())
            .map(|d| Path::new(d).join(&*crate::os::name_path(name)))
            .find(|c| c.is_file())
    }
}

/// kpathsea's `kpathsea_absolute_p (kpse, name, true)`
/// (third_party/kpathsea/absolute.c): whether `name` is absolute or
/// explicitly relative, which kpathsea opens as given and never looks for
/// along a search path (pathsearch.c `search`). `dosish` is kpathsea's
/// `DOSISH` (config.h 37-42: Windows), a parameter so that both branches are
/// compiled and tested on every host. Bytes, as the C does:
/// - absolute.c 38: a leading directory separator, `/`, or under DOSISH also
///   `\` (c-pathch.h 38); this covers WIN32's UNC names (absolute.c 43-47);
/// - absolute.c 41 (DOSISH): any first byte, then the device separator `:`
///   (c-pathch.h 35), so `C:x` as well as `C:\x`;
/// - absolute.c 53-62: `.` then a separator, or `..` then a separator.
fn kpse_absolute_p(name: &str, dosish: bool) -> bool {
    let b = name.as_bytes();
    let sep = |i: usize| matches!(b.get(i), Some(b'/')) || (dosish && b.get(i) == Some(&b'\\'));
    let absolute = sep(0) || (dosish && !b.is_empty() && b.get(1) == Some(&b':'));
    let explicit_relative =
        b.first() == Some(&b'.') && (sep(1) || (b.get(1) == Some(&b'.') && sep(2)));
    absolute || explicit_relative
}

/// [`kpse_absolute_p`] for the host: `DOSISH` exactly on Windows.
fn kpse_absolute(name: &str) -> bool {
    kpse_absolute_p(name, cfg!(windows))
}

// ---------------------------------------------------------------------------

/// A TeX Live found without a shell environment (DESIGN.md 4.4): a GUI app
/// inherits launchd's environment, whose PATH is `/usr/bin:/bin:/usr/sbin:/sbin`,
/// so the TeX Live a user's terminal would run is looked for explicitly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TexLiveInstall {
    /// The directory holding `kpsewhich` (and `pdftex`), as found.
    pub bin: PathBuf,
    /// Why this one: which rule of [`discover_texlive`] found it.
    pub how: String,
}

impl TexLiveInstall {
    /// One line for reports: `/Library/TeX/texbin (MacTeX...) -> /usr/local/texlive/2026/bin/universal-darwin`.
    pub fn describe(&self) -> String {
        let real = std::fs::canonicalize(self.bin.join(crate::os::exe_name("kpsewhich")))
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf));
        match real {
            Some(r) if r != self.bin => {
                format!("{} ({}) -> {}", self.bin.display(), self.how, r.display())
            }
            _ => format!("{} ({})", self.bin.display(), self.how),
        }
    }
}

/// The candidate `bin` directories, in the order [`discover_texlive`] tries
/// them, each with the rule that proposes it:
///
/// 1. `FLASHTEX_TEXLIVE_BIN`, if set (and only it);
/// 2. the process's own `PATH`, which is the login shell's when the engine
///    is started from a terminal;
/// 3. on macOS, the PATH a login shell starts from: `/etc/paths`, then each
///    file of `/etc/paths.d` in name order, as `path_helper(8)` builds it
///    (MacTeX installs `/etc/paths.d/TeX` with `/Library/TeX/texbin`);
/// 4. MacTeX's `/Library/TeX/texbin`;
/// 5. `install-tl`'s default and common `TEXDIR`s, newest year first:
///    `/usr/local/texlive/<year>/bin/<arch>`, `~/texlive/<year>/bin/<arch>`,
///    `/opt/texlive/<year>/bin/<arch>`;
/// 6. Homebrew and distribution directories: `/opt/homebrew/bin`,
///    `/usr/local/bin`, `/usr/bin`.
///
/// On Windows, 3, 4 and 6 do not apply and 5 is `install-tl`'s Windows
/// default, `%SystemDrive%\texlive\<year>\bin\<arch>`; `kpsewhich` is
/// `kpsewhich.exe`.
pub fn texlive_candidates() -> Vec<(PathBuf, String)> {
    let mut c: Vec<(PathBuf, String)> = vec![];
    if let Some(d) = std::env::var_os("FLASHTEX_TEXLIVE_BIN") {
        c.push((PathBuf::from(d), "FLASHTEX_TEXLIVE_BIN".into()));
        return c;
    }
    if let Some(path) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&path) {
            if d.is_absolute() {
                c.push((d, "PATH".into()));
            }
        }
    }
    if cfg!(target_os = "macos") {
        let mut files = vec![PathBuf::from("/etc/paths")];
        if let Ok(rd) = std::fs::read_dir("/etc/paths.d") {
            let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
            // path_helper reads the directory in byte order of the names.
            v.sort();
            files.extend(v);
        }
        for f in files {
            if let Ok(t) = std::fs::read_to_string(&f) {
                for l in t.lines().map(str::trim).filter(|l| l.starts_with('/')) {
                    c.push((
                        PathBuf::from(l),
                        format!("login-shell PATH ({})", f.display()),
                    ));
                }
            }
        }
    }
    let mut roots = vec![];
    if cfg!(windows) {
        // install-tl's Windows default, `%SystemDrive%\texlive\<year>`
        // (bin\windows since 2023, bin\win32 before).
        let drive = std::env::var_os("SystemDrive").unwrap_or_else(|| "C:".into());
        let mut r = drive;
        r.push("\\texlive");
        roots.push(PathBuf::from(r));
    } else {
        c.push((PathBuf::from("/Library/TeX/texbin"), "MacTeX".into()));
        roots.push(PathBuf::from("/usr/local/texlive"));
        if let Some(h) = std::env::var_os("HOME") {
            roots.push(PathBuf::from(h).join("texlive"));
        }
        roots.push(PathBuf::from("/opt/texlive"));
    }
    for root in roots {
        let Ok(rd) = std::fs::read_dir(&root) else {
            continue;
        };
        let mut years: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.len() == 4 && n.bytes().all(|b| b.is_ascii_digit()))
            })
            .collect();
        years.sort();
        for y in years.into_iter().rev() {
            if let Ok(rd) = std::fs::read_dir(y.join("bin")) {
                let mut arches: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
                arches.sort();
                for a in arches {
                    c.push((a, format!("TeX Live installer TEXDIR ({})", y.display())));
                }
            }
        }
    }
    if !cfg!(windows) {
        for d in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"] {
            c.push((PathBuf::from(d), "system directory".into()));
        }
    }
    c
}

/// The user's TeX Live: the first of [`texlive_candidates`] that holds
/// `kpsewhich`, which is the `kpsewhich` a login shell would run unless
/// the user's shell start-up files change PATH.
pub fn discover_texlive() -> Option<TexLiveInstall> {
    texlive_candidates()
        .into_iter()
        .find(|(d, _)| d.join(crate::os::exe_name("kpsewhich")).is_file())
        .map(|(bin, how)| TexLiveInstall { bin, how })
}

/// The `bin` directory of [`discover_texlive`].
pub fn find_texlive_bin() -> Option<PathBuf> {
    discover_texlive().map(|t| t.bin)
}

#[cfg(feature = "kpathsea")]
pub use kpse::KpathseaResolver;

/// The variables a [`KpathseaResolver`] put in this process's environment
/// to configure kpathsea (`kpathsea_xputenv` is `putenv`), each with the
/// value it put last. They are the resolver's search paths, not a user's
/// override of them (`formats::env_overrides_path`, #2316).
static RESOLVER_ENV: std::sync::Mutex<Option<std::collections::HashMap<String, String>>> =
    std::sync::Mutex::new(None);

#[cfg_attr(not(feature = "kpathsea"), allow(dead_code))]
fn record_resolver_env(env: &[(String, String)]) {
    let mut m = RESOLVER_ENV.lock().unwrap_or_else(|p| p.into_inner());
    let m = m.get_or_insert_with(std::collections::HashMap::new);
    for (k, v) in env {
        m.insert(k.clone(), v.clone());
    }
}

/// Is the environment's `var` the value a resolver of this process put
/// there itself, rather than one it inherited?
pub fn env_set_by_resolver(var: &str) -> bool {
    let m = RESOLVER_ENV.lock().unwrap_or_else(|p| p.into_inner());
    m.as_ref()
        .and_then(|m| m.get(var))
        .is_some_and(|v| std::env::var_os(var).is_some_and(|e| e == v.as_str()))
}

/// The `kpse_make_tex_discard_errors` (tex.ch [49.1265]) that every
/// kpathsea instance started from now on begins with, whether or not a
/// resolver exists yet; [`FileResolver::set_make_tex_discard_errors`] also
/// sets a live instance's. Nothing without kpathsea.
pub fn set_kpathsea_make_tex_discard_errors(discard: bool) {
    #[cfg(feature = "kpathsea")]
    {
        extern "C" {
            fn flashtex_kpse_set_make_tex_discard_errors(
                k: *mut std::ffi::c_void,
                discard: std::ffi::c_int,
            );
        }
        // SAFETY: a null instance: the shim only keeps the flag.
        unsafe {
            flashtex_kpse_set_make_tex_discard_errors(
                std::ptr::null_mut(),
                discard as std::ffi::c_int,
            )
        }
    }
    #[cfg(not(feature = "kpathsea"))]
    let _ = discard;
}

/// Unit tests that set the process's mktex discard flag hold this.
// (public for flashtex-engine's tests, which flip the flag too)
#[doc(hidden)]
pub static MKTEX_DISCARD_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// What [`set_kpathsea_make_tex_discard_errors`] last set (false without
/// kpathsea).
pub fn kpathsea_make_tex_discard_errors() -> bool {
    #[cfg(feature = "kpathsea")]
    {
        extern "C" {
            fn flashtex_kpse_get_make_tex_discard_errors(
                k: *mut std::ffi::c_void,
            ) -> std::ffi::c_int;
        }
        // SAFETY: a null instance: the shim reads its own flag.
        unsafe { flashtex_kpse_get_make_tex_discard_errors(std::ptr::null_mut()) != 0 }
    }
    #[cfg(not(feature = "kpathsea"))]
    false
}

/// kpathsea's `kpathsea_version_string` (`kpathsea version 6.4.2`), from the
/// vendored library; empty without it.
pub fn kpathsea_version() -> String {
    #[cfg(feature = "kpathsea")]
    {
        extern "C" {
            static kpathsea_version_string: *const std::ffi::c_char;
        }
        // SAFETY: a NUL-terminated string constant of the linked kpathsea.
        unsafe { std::ffi::CStr::from_ptr(kpathsea_version_string) }
            .to_string_lossy()
            .into_owned()
    }
    #[cfg(not(feature = "kpathsea"))]
    String::new()
}

#[cfg(feature = "kpathsea")]
mod kpse {
    use super::{FileResolver, Format, LookupDirs};
    use std::collections::{HashMap, HashSet};
    use std::ffi::{c_char, c_int, c_void, CStr, CString};
    use std::path::{Path, PathBuf};

    /// kpathsea mapped ls-R's index from the cache file `file`, or wrote it
    /// (`wrote`): `cachetidy` keeps what is in use and removes the old ones.
    #[cfg(feature = "distribution")]
    extern "C" fn lsr_used(file: *const c_char, wrote: c_int) {
        // SAFETY: db.c's file name, NUL-terminated, for this call.
        let file = unsafe { CStr::from_ptr(file) };
        let Ok(file) = file.to_str().map(Path::new) else {
            return;
        };
        crate::cachetidy::in_use(file);
        if let Some(cache) = file.ancestors().nth(2).filter(|_| wrote != 0) {
            crate::cachetidy::after_write(cache);
        }
    }

    /// Where kpathsea keeps ls-R's packed index (db.c, `packed_build`):
    /// `<format cache>/lsr`, beside the font maps' cache (DESIGN.md §4.4),
    /// or none when the format cache is off. Set once, before the first
    /// instance reads ls-R.
    fn set_lsr_cache() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            #[cfg(feature = "distribution")]
            if crate::formats::cache_enabled() {
                if let Some(d) = crate::formats::cache_dir().map(|d| d.join("lsr")) {
                    if std::fs::create_dir_all(&d).is_ok() {
                        // keyed by the engine build too: another build's
                        // parse is never read
                        let salt = CString::new(crate::formats::engine_id()).ok();
                        if let (Ok(c), Some(s)) =
                            (CString::new(d.to_string_lossy().as_bytes()), salt)
                        {
                            // SAFETY: the C side copies both strings.
                            unsafe {
                                flashtex_kpse_set_lsr_cache(c.as_ptr(), s.as_ptr(), lsr_used)
                            };
                        }
                    }
                }
            }
        });
    }

    extern "C" {
        fn flashtex_kpse_new(
            argv0: *const c_char,
            progname: *const c_char,
            engine: *const c_char,
            env: *const *const c_char,
            mktextfm: c_int,
        ) -> *mut c_void;
        fn flashtex_kpse_find_ex(
            k: *mut c_void,
            name: *const c_char,
            format: c_int,
            must_exist: c_int,
            made: *mut c_int,
        ) -> *mut c_char;
        fn flashtex_kpse_find_unmade(
            k: *mut c_void,
            name: *const c_char,
            format: c_int,
            must_exist: c_int,
        ) -> *mut c_char;
        fn flashtex_kpse_close_missfont(k: *mut c_void);
        fn flashtex_kpse_missfont_take(
            k: *mut c_void,
            len: *mut usize,
            lost: *mut c_int,
        ) -> *mut c_char;
        fn flashtex_kpse_missfont_settle(k: *mut c_void, bytes: *const c_char, n: usize) -> c_int;
        fn flashtex_kpse_missfont_run(k: *mut c_void);
        fn flashtex_kpse_format(k: *mut c_void, name: *const c_char) -> c_int;
        #[cfg(feature = "distribution")]
        fn flashtex_kpse_set_lsr_cache(
            dir: *const c_char,
            salt: *const c_char,
            used: extern "C" fn(*const c_char, c_int),
        );
        fn flashtex_kpse_find(k: *mut c_void, name: *const c_char, format: c_int) -> *mut c_char;
        fn flashtex_kpse_var_value(k: *mut c_void, var: *const c_char) -> *mut c_char;
        fn flashtex_kpse_var_value_prog(
            k: *mut c_void,
            var: *const c_char,
            prog: *const c_char,
        ) -> *mut c_char;
        fn flashtex_kpse_free(p: *mut c_void);
        fn flashtex_kpse_set_make_tex_discard_errors(k: *mut c_void, discard: c_int);
        fn flashtex_kpse_get_make_tex_discard_errors(k: *mut c_void) -> c_int;
        fn flashtex_kpse_name_ok(k: *mut c_void, name: *const c_char, write: c_int) -> c_int;
        fn flashtex_kpse_name_ok_as(
            k: *mut c_void,
            name: *const c_char,
            write: c_int,
            invocation: *const c_char,
        ) -> c_int;
        fn flashtex_kpse_name_ok_silent(k: *mut c_void, name: *const c_char, write: c_int)
            -> c_int;
        fn flashtex_kpse_find_on_path(
            k: *mut c_void,
            name: *const c_char,
            format: c_int,
            must_exist: c_int,
            raw: *const c_char,
        ) -> *mut c_char;
        fn flashtex_kpse_cnf_value(k: *mut c_void, var: *const c_char) -> *mut c_char;
        fn flashtex_kpse_find_all(
            k: *mut c_void,
            name: *const c_char,
            format: c_int,
        ) -> *mut *mut c_char;
        fn flashtex_kpse_free_list(list: *mut *mut c_char);
        fn flashtex_kpse_disk_dirs(k: *mut c_void, format: c_int) -> *mut *mut c_char;
        fn flashtex_kpse_forget_disk_dirs(k: *mut c_void);
        fn flashtex_kpse_make_enabled(k: *mut c_void, format: c_int) -> c_int;
        fn flashtex_kpse_try_names(
            k: *mut c_void,
            format: c_int,
            name: *const c_char,
        ) -> *mut *mut c_char;
        fn flashtex_kpse_init_pk(
            k: *mut c_void,
            prefix: *const c_char,
            dpi: std::ffi::c_uint,
            mode: *const c_char,
        );
        fn flashtex_kpse_find_pk(
            k: *mut c_void,
            name: *const c_char,
            dpi: std::ffi::c_uint,
            make: c_int,
            ret_name: *mut *mut c_char,
            ret_dpi: *mut std::ffi::c_uint,
            made: *mut c_int,
        ) -> *mut c_char;
        fn flashtex_kpse_format_path(k: *mut c_void, format: c_int) -> *const c_char;
        fn flashtex_kpse_has_alias(k: *mut c_void, name: *const c_char) -> c_int;
        fn flashtex_kpse_readable(k: *mut c_void, path: *const c_char) -> c_int;
        fn flashtex_kpse_db_hazard(
            k: *mut c_void,
            format: c_int,
            name: *const c_char,
            dirs: *mut *mut *mut c_char,
        ) -> c_int;
        fn flashtex_kpse_search_dirs(
            k: *mut c_void,
            format: c_int,
            found: *const c_char,
        ) -> *mut *mut c_char;
        #[cfg(unix)]
        fn flashtex_casefold_probe(
            k: *mut c_void,
            name: *const c_char,
            absent: *mut c_int,
        ) -> c_int;
    }

    /// TeX Live's kpathsea, vendored and linked (third_party/kpathsea).
    pub struct KpathseaResolver {
        k: *mut c_void,
        formats: HashMap<Format, c_int>,
        what: String,
        memo: Memo,
        /// The formats looked up so far, and every directory kpathsea has
        /// expanded their search paths to on disk (`refresh_disk_dirs`), as
        /// of the last check.
        disk: (std::collections::BTreeSet<c_int>, Vec<DiskDir>),
        /// What the last check that found every one of them unchanged had
        /// asked (`fswatch::Asked`), and for how many formats.
        disk_asked: Option<(crate::fswatch::Asked, usize)>,
        /// Per format looked up, the set of directories kpathsea has
        /// expanded its search path to on disk (`flashtex_kpse_disk_dirs`),
        /// as it is until kpathsea forgets its expansions
        /// (`refresh_disk_dirs`).
        searched: HashMap<c_int, std::sync::Arc<Vec<String>>>,
    }

    /// A directory kpathsea expanded a search path to on disk, as of the
    /// last check (`refresh_disk_dirs`).
    struct DiskDir {
        dir: String,
        /// Its signature then (`None`: not there).
        sig: Option<crate::statsig::StatSig>,
        /// What kpathsea's expansion reads of it (`subdirs`), listed after
        /// `sig` was taken and before kpathsea walked the directory for the
        /// expansion it has now; kept where `sig` was racy, so that the next
        /// check can compare the listing instead. A directory first seen
        /// after kpathsea walked it has none: a listing taken then could
        /// already show a change the walk missed.
        subdirs: Option<Subdirs>,
    }

    /// `subdirs`: each subdirectory's name and its entry's file number, in
    /// the order the directory gives them.
    type Subdirs = Vec<(std::ffi::OsString, u64)>;

    /// What kpathsea's `//` expansion reads of the directory `d`
    /// (elt-dirs.c, `do_subdir`): its entries that do not begin with `.`
    /// and are directories, a link followed (`kpathsea_dir_links` stats
    /// them), in `readdir`'s order, which is the expansion's order. Each
    /// with its entry's file number, so that a subdirectory removed and
    /// made again between two listings is a change. Whether a subdirectory
    /// is searched for further subdirectories (the link-count leaf rule)
    /// depends on its own entries, which its own listing covers. `None` if
    /// it cannot be listed.
    fn subdirs(d: &str) -> Option<Subdirs> {
        let mut v = vec![];
        for e in std::fs::read_dir(d).ok()? {
            let e = e.ok()?;
            let n = e.file_name();
            if n.as_encoded_bytes().first() == Some(&b'.') {
                continue;
            }
            let t = e.file_type().ok()?;
            let dir = if t.is_symlink() {
                std::fs::metadata(e.path()).is_ok_and(|m| m.is_dir())
            } else {
                t.is_dir()
            };
            if dir {
                #[cfg(unix)]
                let ino = std::os::unix::fs::DirEntryExt::ino(&e);
                #[cfg(not(unix))]
                let ino = 0;
                v.push((n, ino));
            }
        }
        Some(v)
    }

    /// Whether, in the directory `d`, kpathsea finds nothing under a name
    /// it tries (`name`, or `name.` and a suffix, matched as a
    /// case-insensitive file system may match them: `lookupproof::fold`)
    /// except the answer, `found_base`, when `d` is the answer's directory,
    /// `found_dir` (`Memo`). With `ascii_only`, any entry whose name is not
    /// ASCII fails too: `fold` does not cover normalization (NFC against
    /// NFD), and the check made again on a racy directory takes no such
    /// risk.
    fn tried_names_clear(
        d: &str,
        name: &str,
        found_dir: Option<&Path>,
        found_base: Option<&std::ffi::OsStr>,
        ascii_only: bool,
    ) -> Result<(), &'static str> {
        crate::os::io_time(crate::os::io::LISTING, || {
            tried_names_clear_timed(d, name, found_dir, found_base, ascii_only)
        })
    }

    fn tried_names_clear_timed(
        d: &str,
        name: &str,
        found_dir: Option<&Path>,
        found_base: Option<&std::ffi::OsStr>,
        ascii_only: bool,
    ) -> Result<(), &'static str> {
        let lname = crate::lookupproof::fold(name);
        let dotted = format!("{lname}.");
        let here = found_dir.is_some_and(|fd| Path::new(d).components().eq(fd.components()));
        for entry in std::fs::read_dir(d)
            .map_err(|_| "a directory cannot be listed")?
            .flatten()
        {
            let en = entry.file_name();
            if ascii_only && !en.as_encoded_bytes().is_ascii() {
                return Err("an entry whose name is not ASCII");
            }
            let l = crate::lookupproof::fold(&en.to_string_lossy());
            if l != lname && !l.starts_with(&dotted) {
                continue;
            }
            // a name kpathsea tries here, other than the answer
            if !(here && Some(en.as_os_str()) == found_base) {
                return Err("another entry under a name kpathsea tries");
            }
        }
        Ok(())
    }

    /// The session's lookup memo: a lookup's answer, kept while everything
    /// kpathsea's answer depends on is unchanged, so that a lookup made
    /// again (every compile reloads the fonts and packages its restart point
    /// had not loaded yet) costs a `stat` per directory instead of kpathsea's
    /// disk search. Where a tree has no `ls-R` (a user's `TEXMFVAR` with
    /// mktextfm's directories, `TEXMFHOME`), kpathsea tries the name in
    /// every directory of the `//` subtree and then, case-insensitively,
    /// lists every one of them again (`casefold_readable_file`): about a
    /// millisecond per font on mac-m1max-a, a quarter of a keystroke.
    ///
    /// What kpathsea's answer depends on, beyond its own per-process state
    /// (texmf.cnf, the ls-R databases, the `//` expansions it caches,
    /// texfonts.map), which a remembered answer shares:
    /// - the working directory, and the format's search path;
    /// - the listing of every directory it searches on disk before the one
    ///   that held the answer (all of them for "not found"), and that one:
    ///   each directory's signature (`StatSig`: a file added, removed or
    ///   renamed changes it; git's racy rule, a signature taken within the
    ///   file system's time granularity of the change equals nothing).
    ///   A directory whose signature is not the one recorded is listed
    ///   again and checked as `remember` checks it (TITLE-WARMUP): a racy
    ///   signature says nothing either way, and the listing, taken after a
    ///   fresh signature, is what the signature stands for. This holds only
    ///   while kpathsea expands the format's search path to the set of
    ///   directories it did when the entry was made (`searched`), so that a
    ///   directory made since, which the entry never listed, is not
    ///   searched;
    /// - the answer itself, still a readable regular file
    ///   (`kpathsea_readable_file`; what it holds does not change the
    ///   answer, a name);
    /// - entries of those directories kpathsea tried and passed over (a
    ///   dangling symbolic link or an unreadable file under a name it tries)
    ///   could become readable without changing their directory: a lookup
    ///   that met one is not remembered.
    /// - likewise an ls-R entry under the name (or the name with a suffix)
    ///   with no readable file on disk: kpathsea's database search checks
    ///   each entry on disk (`db.c`), so the file's appearing would change
    ///   the answer with no directory of the search changing; an ls-R alias
    ///   too (`flashtex_kpse_db_hazard`). An `!!` element is taken as where
    ///   the answer was found only by kpathsea's own database search.
    ///
    /// Not remembered either: absolute and relative names and names with a
    /// directory, variables or `~` (kpathsea expands them; they are cheap
    /// anyway), a name with a fontmap alias, an answer an mktex script made,
    /// "not found" where an mktex script may run (`must_exist`), and where
    /// an element of the path is not `!!` but has an `ls-R`.
    ///
    /// **Deferred** ([`FileResolver::defer_memo`], a compile from the
    /// format). Making an entry costs a listing of every directory searched
    /// and kpathsea's database checks, and checking one a drain of the file
    /// events and a signature per directory: on a cold open about 5% of the
    /// instructions to the first page, for lookups that are nearly all new
    /// (a package once, a figure tried under each extension, `\pdffilesize`
    /// and then `\input` of one name) and that the memo would only serve
    /// again from the same run. So inside the span a lookup with no entry
    /// makes none: its key is noted and the lookup's answer is kpathsea's,
    /// as with the memo off. An entry made before the span is still checked
    /// and used. At the end of the span each key noted is looked up again
    /// and remembered then, exactly as a miss at that moment is, so the
    /// compiles after it (a keystroke, a preamble edit) find the entries a
    /// span made with the memo on would have left.
    ///
    /// Sound because nothing but the memo itself reads an entry. The answer
    /// to a lookup inside the span is kpathsea's own, which an entry only
    /// ever stands for; the read journal's directories (`lookup_dirs`) are
    /// then made from kpathsea's state (`lookup_dirs_now`) rather than taken
    /// from an entry's `deps`, which are by construction what that gives
    /// again. An entry made at the end is the proof of the lookup made at
    /// the end, not of the one inside the span: every fact it records (the
    /// working directory, the format's path, each directory's signature
    /// taken before its listing, the answer) is taken then, by the same
    /// `remember` as for any miss, so it holds exactly while what it
    /// recorded is unchanged, whatever changed during the span. A
    /// `must_exist` lookup is made again without `must_exist`, so that no
    /// mktex script runs for it: kpathsea's first pass is that lookup, and
    /// a `must_exist` lookup answers what it finds; when it finds nothing
    /// the key is dropped (the memo does not keep "not found" there
    /// anyway). Before those lookups the disk directories are refreshed
    /// ([`FileResolver::refresh_disk_dirs`]), as at a compile's start: an
    /// entry signs the directories as they are at the end, so kpathsea's
    /// expansion of `//` must be the one of the end too, not the one cached
    /// at the span's start (a subdirectory made during the span).
    ///
    /// `FLASHTEX_LOOKUP_MEMO=off` turns the memo off.
    #[derive(Default)]
    struct Memo {
        entries: HashMap<(String, c_int, u8), MemoEntry>,
        off: Option<bool>,
        /// The entry the last lookup was answered from (a hit), or made (a
        /// miss that was remembered): the one whose `deps` the
        /// `lookup_dirs` right after it may use and keep. Any other lookup
        /// clears it.
        last: Option<(String, c_int, u8)>,
        /// Inside [`FileResolver::defer_memo`]: the keys of the new
        /// lookups to remember at its end, in the order first made (and as
        /// a set).
        #[allow(clippy::type_complexity)]
        deferred: Option<(Vec<(String, c_int, u8)>, HashSet<(String, c_int, u8)>)>,
    }

    struct MemoEntry {
        cwd: PathBuf,
        path: Vec<u8>,
        found: Option<PathBuf>,
        /// Each directory searched and its signature, taken before it was
        /// last listed (by `remember`, or again by `still_holds`).
        dirs: Vec<(String, crate::statsig::StatSig)>,
        /// `KpathseaResolver::searched` for its format when it was made.
        searched: std::sync::Arc<Vec<String>>,
        /// `lookup_dirs` for this lookup and its answer, as it was made
        /// right after the lookup that made or last vouched for the entry
        /// (lane T7-FULL10: on a memo hit it is what kpathsea's search
        /// state, which the hit has just found unchanged, gives again,
        /// and it cost five `stat`/`access` calls a font load). Dropped
        /// when a directory's signature changed and the entry was kept by
        /// listing it again.
        deps: Option<Result<LookupDirs, &'static str>>,
    }

    /// `lookup_dirs` answered from a memo entry (measurement, the tests).
    static DEPS_HITS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    /// Lookups the memo answered, and those it did not (measurement).
    static MEMO_HITS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    static MEMO_MISSES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    /// Times kpathsea's `//` expansions were forgotten (measurement).
    static DISK_FORGETS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    /// A name kpathsea looks up through its search path as given: no
    /// directory, no variable or `~` to expand.
    fn memo_name(name: &str) -> bool {
        // (`\0`: a name that is not UTF-8, `os::name_from_bytes`)
        !name.is_empty() && !name.contains(['/', '\\', '$', '~', ':', '{', '}', '!', '\0'])
    }

    /// A name as kpathsea takes it: its own bytes (`os::name_bytes`).
    fn c_name(name: &str) -> Option<CString> {
        CString::new(crate::os::name_bytes(name).into_owned()).ok()
    }

    // One kpathsea instance, used from one thread at a time.
    unsafe impl Send for KpathseaResolver {}

    fn take(p: *mut c_char) -> Option<String> {
        if p.is_null() {
            return None;
        }
        let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
        unsafe { flashtex_kpse_free(p as *mut c_void) };
        Some(s)
    }

    /// [`take`] of a path kpathsea found: its bytes, whether or not they
    /// are UTF-8 (#2524).
    fn take_path(p: *mut c_char) -> Option<PathBuf> {
        if p.is_null() {
            return None;
        }
        let b = unsafe { CStr::from_ptr(p) }.to_bytes().to_vec();
        unsafe { flashtex_kpse_free(p as *mut c_void) };
        Some(crate::os::path_from_bytes(&b))
    }

    impl KpathseaResolver {
        /// A NULL-terminated list of strings from the shim, freed; `None`
        /// for NULL.
        fn list(&self, list: *mut *mut c_char) -> Option<Vec<String>> {
            if list.is_null() {
                return None;
            }
            let mut out = vec![];
            // SAFETY: a NULL-terminated array of NUL-terminated strings,
            // freed once below.
            unsafe {
                let mut p = list;
                while !(*p).is_null() {
                    out.push(CStr::from_ptr(*p).to_string_lossy().into_owned());
                    p = p.add(1);
                }
                flashtex_kpse_free_list(list);
            }
            Some(out)
        }

        /// kpathsea's `make_tex_discard_errors` for this resolver: its
        /// instance's, or (not started yet) the one it will start with.
        pub fn make_tex_discard_errors(&self) -> bool {
            // SAFETY: the live instance or null; the shim only reads.
            unsafe { flashtex_kpse_get_make_tex_discard_errors(self.k) != 0 }
        }

        /// kpathsea configured exactly as `kpsewhich -progname=PROGNAME
        /// -engine=ENGINE` run from `bin_dir` would be. `bin_dir` is what
        /// kpathsea derives SELFAUTOLOC and friends from, and through them
        /// where texmf.cnf is, so no environment variable is needed.
        pub fn for_texlive(bin_dir: &Path, progname: &str, engine: &str) -> KpathseaResolver {
            let argv0 = bin_dir.join(crate::os::exe_name("kpsewhich"));
            // Not on Windows: canonical paths there are `\\?\` verbatim
            // paths, which kpathsea's SELFAUTO* parsing does not expect, and
            // TeX Live's Windows bin directory has no links to resolve.
            #[cfg(not(windows))]
            let argv0 = std::fs::canonicalize(&argv0).unwrap_or(argv0);
            Self::new(
                &argv0,
                progname,
                engine,
                &[],
                format!("kpathsea ({})", bin_dir.display()),
                true,
            )
        }

        /// kpathsea set up from this program's own path, as web2c's
        /// `kpse_set_program_name(argv[0], ...)` sets it up: SELFAUTOLOC and
        /// friends are this executable's directories, so texmf.cnf is found
        /// through `TEXMFCNF`.
        pub fn for_self(progname: &str, engine: &str) -> KpathseaResolver {
            let argv0 = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("pdftex"));
            Self::new(
                &argv0,
                progname,
                engine,
                &[],
                "kpathsea (this program)".into(),
                true,
            )
        }

        /// A Tectonic-style bundle: one flat directory of files, no texmf.cnf,
        /// no ls-R. Every search path is set to that directory, so lookups keep
        /// kpathsea's suffix rules (`\input foo` finds `foo.tex`) exactly.
        pub fn for_bundle(dir: &Path, progname: &str, engine: &str) -> KpathseaResolver {
            let d = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
            let d = d.to_string_lossy().into_owned();
            Self::for_bundle_paths(&d, &format!(".:{d}"), &d, &[], progname, engine)
        }

        /// A fetched bundle's tree (src/bundle/): a TeX Live root
        /// (`texmf-dist/`, `texmf-var/`) under `root`, each tree with an
        /// `ls-R` listing every file of the bundle in it.
        ///
        /// With TeX Live's own `texmf-dist/web2c/texmf.cnf` there, kpathsea
        /// reads it, so every search path and setting is TeX Live's, and
        /// only the tree variables are set, as an installation's own
        /// `SELFAUTOPARENT` would set them: `TEXMFROOT` is `root`,
        /// `TEXMFDIST` and `TEXMFSYSVAR` its trees, `TEXMFSYSCONFIG` its
        /// `texmf-config` (what the installation configured, e.g. the paper
        /// size in `pdftexconfig.tex`, when the bundle carries it), and the
        /// user and site trees (`TEXMFHOME`, `TEXMFVAR`, `TEXMFCONFIG`,
        /// `TEXMFLOCAL`) point at empty directories inside `root`, since a
        /// machine without TeX Live has none. Without a texmf.cnf, every
        /// search path is `.` and each tree's database (`!!tree//`).
        pub fn for_bundle_tree(root: &Path, progname: &str, engine: &str) -> KpathseaResolver {
            let d = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
            let d = d.to_string_lossy().into_owned();
            let cnf = format!("{d}/texmf-dist/web2c");
            let _ = std::fs::create_dir_all(&cnf);
            if Path::new(&cnf).join("texmf.cnf").is_file() {
                let mut env: Vec<(String, String)> = vec![
                    ("TEXMFCNF".into(), cnf.clone()),
                    ("TEXMFROOT".into(), d.clone()),
                    ("TEXMFDIST".into(), format!("{d}/texmf-dist")),
                    ("TEXMFSYSVAR".into(), format!("{d}/texmf-var")),
                ];
                for (v, sub) in [
                    ("TEXMFSYSCONFIG", "texmf-config"),
                    ("TEXMFLOCAL", "texmf-local"),
                    ("TEXMFHOME", "texmf-home"),
                    ("TEXMFVAR", "texmf-user-var"),
                    ("TEXMFCONFIG", "texmf-user-config"),
                ] {
                    env.push((v.into(), format!("{d}/{sub}")));
                }
                let argv0 =
                    std::env::current_exe().unwrap_or_else(|_| PathBuf::from(&d).join("flashtex"));
                return Self::new(
                    &argv0,
                    progname,
                    engine,
                    &env,
                    format!("kpathsea bundle tree ({d}, TeX Live's texmf.cnf)"),
                    false,
                );
            }
            let mut trees: Vec<String> = std::fs::read_dir(&d)
                .map(|rd| {
                    rd.flatten()
                        .filter(|e| e.path().join("ls-R").is_file())
                        .map(|e| e.path().to_string_lossy().into_owned())
                        .collect()
                })
                .unwrap_or_default();
            trees.sort();
            let search: String = std::iter::once(".".to_string())
                .chain(trees.iter().map(|t| format!("!!{t}//")))
                .collect::<Vec<_>>()
                .join(":");
            Self::for_bundle_paths(
                &d,
                &search,
                &cnf,
                &[("TEXMFDBS".into(), trees.join(":"))],
                progname,
                engine,
            )
        }

        fn for_bundle_paths(
            d: &str,
            search: &str,
            cnf: &str,
            extra: &[(String, String)],
            progname: &str,
            engine: &str,
        ) -> KpathseaResolver {
            let d = d.to_string();
            let mut env: Vec<(String, String)> = vec![
                // An existing directory with no texmf.cnf in it would make
                // kpathsea warn; point it at the bundle and set everything.
                ("TEXMFCNF".into(), cnf.to_string()),
                ("TEXMF".into(), d.clone()),
                ("TEXMFDOTDIR".into(), ".".into()),
                // TeX Live 2026's texmf.cnf: restricted \write18 and its list
                // of allowed commands (DESIGN.md 4.5), which the engine
                // reads as `kpse_var_value` there.
                ("shell_escape".into(), "p".into()),
                (
                    "shell_escape_commands".into(),
                    super::TEXLIVE_SHELL_ESCAPE_COMMANDS.into(),
                ),
            ];
            for v in [
                "TEXINPUTS",
                "TFMFONTS",
                "TEXFORMATS",
                "T1FONTS",
                "ENCFONTS",
                "TEXFONTMAPS",
                "VFFONTS",
                "BIBINPUTS",
                "BSTINPUTS",
                "PKFONTS",
                "AFMFONTS",
                "TTFONTS",
                "OPENTYPEFONTS",
                "MISCFONTS",
                "SFDFONTS",
                "INDEXSTYLE",
                "TEXPOOL",
                "MFINPUTS",
                "TEXCONFIG",
            ] {
                env.push((v.into(), search.to_string()));
            }
            env.extend(extra.iter().cloned());
            // kpathsea exits (!) if it cannot find the directory of argv[0], so
            // give it a real one; with TEXMFCNF set, SELFAUTO* are not used.
            let argv0 =
                std::env::current_exe().unwrap_or_else(|_| PathBuf::from(&d).join("flashtex"));
            Self::new(
                &argv0,
                progname,
                engine,
                &env,
                format!("kpathsea bundle ({d})"),
                false,
            )
        }

        fn new(
            argv0: &Path,
            progname: &str,
            engine: &str,
            env: &[(String, String)],
            what: String,
            mktextfm: bool,
        ) -> KpathseaResolver {
            let a = CString::new(argv0.to_string_lossy().as_bytes()).unwrap();
            let p = CString::new(progname).unwrap();
            let e = CString::new(engine).unwrap();
            let kv: Vec<CString> = env
                .iter()
                .flat_map(|(k, v)| {
                    [
                        CString::new(k.as_str()).unwrap(),
                        CString::new(v.as_str()).unwrap(),
                    ]
                })
                .collect();
            let mut ptrs: Vec<*const c_char> = kv.iter().map(|c| c.as_ptr()).collect();
            ptrs.push(std::ptr::null());
            set_lsr_cache();
            super::record_resolver_env(env);
            // `kpathsea_set_program_name` works the program's directory out in
            // static buffers (progname.c's `StripFirst`, `StripLast`,
            // `expand_symlinks`), and exits the process when it finds none:
            // one at a time.
            static STARTING: std::sync::Mutex<()> = std::sync::Mutex::new(());
            let starting = STARTING
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let k = unsafe {
                flashtex_kpse_new(
                    a.as_ptr(),
                    p.as_ptr(),
                    e.as_ptr(),
                    ptrs.as_ptr(),
                    mktextfm as c_int,
                )
            };
            drop(starting);
            let mut formats = HashMap::new();
            for f in Format::all() {
                let n = CString::new(f.kpse_name()).unwrap();
                let id = unsafe { flashtex_kpse_format(k, n.as_ptr()) };
                if id >= 0 {
                    formats.insert(*f, id);
                }
            }
            KpathseaResolver {
                k,
                formats,
                what,
                memo: Memo::default(),
                disk: Default::default(),
                disk_asked: None,
                searched: HashMap::new(),
            }
        }

        /// Every directory kpathsea has expanded the search paths of the
        /// formats looked up so far to on disk, with its signature now.
        fn disk_dirs_now(&self) -> Vec<(String, Option<crate::statsig::StatSig>)> {
            let mut v: Vec<(String, Option<crate::statsig::StatSig>)> = vec![];
            let mut seen = std::collections::HashSet::new();
            for &f in &self.disk.0 {
                // SAFETY: the live instance; the list is freed by `list`.
                let dirs = self
                    .list(unsafe { flashtex_kpse_disk_dirs(self.k, f) })
                    .unwrap_or_default();
                for d in dirs {
                    if seen.insert(d.clone()) {
                        // (inside a check, as the watches vouch for it)
                        let s = crate::fswatch::sig(&d);
                        v.push((d, s));
                    }
                }
            }
            v
        }

        /// The directories kpathsea expands format `f`'s search path to on
        /// disk now (`searched`), in its order.
        fn searched(&mut self, f: c_int) -> std::sync::Arc<Vec<String>> {
            if let Some(s) = self.searched.get(&f) {
                return s.clone();
            }
            // SAFETY: the live instance; the list is freed by `list`.
            let mut v = self
                .list(unsafe { flashtex_kpse_disk_dirs(self.k, f) })
                .unwrap_or_default();
            // (a set: kpathsea moves a directory it found a file in to the
            // front of its element's list, which reorders it lookup by
            // lookup; the memo's entries depend on which directories are
            // searched, as its signature check does)
            v.sort();
            v.dedup();
            let s = std::sync::Arc::new(v);
            self.searched.insert(f, s.clone());
            s
        }

        /// Turn the lookup memo on or off for this resolver (`Memo`; the
        /// tests compare its answers with kpathsea's own).
        pub fn set_memo(&mut self, on: bool) {
            self.memo.off = Some(!on);
        }

        /// The memo's entries, for the tests.
        #[cfg(test)]
        pub fn memo_len(&self) -> usize {
            self.memo.entries.len()
        }

        /// Lookups the memo answered and lookups it passed to kpathsea, in
        /// this process.
        pub fn memo_counts() -> (u64, u64) {
            use std::sync::atomic::Ordering::Relaxed;
            (MEMO_HITS.load(Relaxed), MEMO_MISSES.load(Relaxed))
        }

        /// kpathsea's case-insensitive search for `path` (pathsearch.c's
        /// `casefold_readable_file`, which a search runs in a directory on
        /// disk where the name is not found as is): whether it is known to
        /// find nothing without listing the directory (`casefold_absent`),
        /// and whether it gives the same as by listing. For the tests.
        #[doc(hidden)]
        #[cfg(unix)]
        pub fn casefold_probe(&self, path: &str) -> (bool, bool) {
            let c = CString::new(path).expect("no NUL");
            let mut absent: c_int = 0;
            // SAFETY: the live instance, a NUL-terminated string, an out
            // parameter the call sets.
            let same = unsafe { flashtex_casefold_probe(self.k, c.as_ptr(), &mut absent) };
            (absent != 0, same != 0)
        }

        /// How many `lookup_dirs` a memo entry answered, in this process.
        pub fn deps_hits() -> u64 {
            DEPS_HITS.load(std::sync::atomic::Ordering::Relaxed)
        }

        /// How many times `refresh_disk_dirs` made kpathsea forget its
        /// `//` expansions, in this process.
        pub fn disk_forgets() -> u64 {
            DISK_FORGETS.load(std::sync::atomic::Ordering::Relaxed)
        }

        fn format_path(&self, f: c_int) -> Vec<u8> {
            let p = unsafe { flashtex_kpse_format_path(self.k, f) };
            if p.is_null() {
                return vec![];
            }
            unsafe { CStr::from_ptr(p) }.to_bytes().to_vec()
        }

        fn readable(&self, path: &Path) -> bool {
            CString::new(path.to_string_lossy().as_bytes())
                .is_ok_and(|c| unsafe { flashtex_kpse_readable(self.k, c.as_ptr()) } != 0)
        }

        /// A lookup through the memo (`Memo`): `kind` tells the kpathsea
        /// calls apart (0 `find`, 1 `find_ex`, 2 `find_ex` with
        /// `must_exist`); `run` makes the lookup, and says whether an mktex
        /// script made the file.
        fn memo_lookup(
            &mut self,
            name: &str,
            f: c_int,
            kind: u8,
            run: impl FnOnce(&mut Self) -> (Option<PathBuf>, bool),
        ) -> (Option<PathBuf>, bool) {
            // (the formats whose disk directories `refresh_disk_dirs` watches)
            self.disk.0.insert(f);
            self.memo.last = None;
            let off = *self.memo.off.get_or_insert_with(|| {
                std::env::var("FLASHTEX_LOOKUP_MEMO").is_ok_and(|v| v == "off")
            });
            if off || !memo_name(name) {
                return run(self);
            }
            use std::sync::atomic::Ordering::Relaxed;
            let key = (name.to_string(), f, kind);
            let searched = if self.memo.entries.contains_key(&key) {
                Some(self.searched(f))
            } else {
                None
            };
            if let (Some(e), Some(searched)) = (self.memo.entries.get(&key), searched) {
                if let Some(fresh) = crate::os::io_time(crate::os::io::HOLDS, || {
                    self.still_holds(e, name, f, &searched)
                }) {
                    MEMO_HITS.fetch_add(1, Relaxed);
                    let e = self.memo.entries.get_mut(&key).expect("just found");
                    if !fresh.is_empty() {
                        e.deps = None;
                    }
                    for (i, sig) in fresh {
                        e.dirs[i].1 = sig;
                    }
                    let found = e.found.clone();
                    self.memo.last = Some(key);
                    return (found, false);
                }
            }
            MEMO_MISSES.fetch_add(1, Relaxed);
            let (found, made) = run(self);
            if let Some(d) = self.memo.deferred.as_mut() {
                // (a stale entry is dropped; the key is remembered at the
                // span's end: `Memo`, "Deferred")
                self.memo.entries.remove(&key);
                if !made && d.1.insert(key.clone()) {
                    d.0.push(key);
                }
                return (found, made);
            }
            let entry = if made {
                Err("an mktex script made it")
            } else {
                self.remember(name, f, kind, found.as_deref())
            };
            if std::env::var_os("FLASHTEX_LOOKUP_MEMO_DEBUG").is_some() {
                eprintln!(
                    "[memo] {name} ({f}/{kind}) -> {found:?}: {}",
                    entry.as_ref().map_or_else(
                        |e| *e,
                        |e| if e.dirs.is_empty() {
                            "remembered (no directory)"
                        } else {
                            "remembered"
                        }
                    )
                );
            }
            match entry.ok() {
                Some(e) => {
                    self.memo.entries.insert(key.clone(), e);
                    self.memo.last = Some(key);
                }
                None => {
                    self.memo.entries.remove(&key);
                }
            }
            (found, made)
        }

        /// Whether `e`, the memo's answer to looking `name` up, still
        /// holds; if so, with the signatures taken for the directories it
        /// listed again (by index in `e.dirs`), for the entry to keep.
        fn still_holds(
            &self,
            e: &MemoEntry,
            name: &str,
            f: c_int,
            searched: &std::sync::Arc<Vec<String>>,
        ) -> Option<Vec<(usize, crate::statsig::StatSig)>> {
            if crate::os::cwd().ok().as_deref() != Some(e.cwd.as_path())
                || self.format_path(f) != e.path
            {
                return None;
            }
            // (the directories outside the document, and the answer, as the
            // watches vouch for them, as of now: `fswatch`)
            let _check = crate::fswatch::check();
            let mut fresh = vec![];
            for (i, (d, sig)) in e.dirs.iter().enumerate() {
                // (taken before the listing: a change after it is a change)
                let now = crate::fswatch::sig(d)?;
                if now == *sig {
                    continue;
                }
                // Changed, or racy then or now: kpathsea finds there what
                // the listing says, read as `remember` read it, while it
                // searches the directories the entry was made with. Only
                // for ASCII names and entries: what a case- and
                // normalization-insensitive file system matches beyond
                // ASCII is left to the signature, as before.
                if !name.is_ascii()
                    || (!std::sync::Arc::ptr_eq(&e.searched, searched) && e.searched != *searched)
                {
                    return None;
                }
                let found_dir = e.found.as_deref().and_then(Path::parent);
                let found_base = e.found.as_deref().and_then(Path::file_name);
                tried_names_clear(d, name, found_dir, found_base, true).ok()?;
                fresh.push((i, now));
            }
            // (the answer is a name: what the file holds does not matter)
            e.found
                .as_deref()
                .is_none_or(|p| {
                    crate::fswatch::readable_as(
                        &p.to_string_lossy(),
                        crate::fswatch::Readable::Kpathsea,
                        |_| self.readable(p),
                    )
                })
                .then_some(fresh)
        }

        /// What `found`, the answer to looking `name` up, depends on
        /// (`Memo`); `None` if it cannot be remembered.
        fn remember(
            &mut self,
            name: &str,
            f: c_int,
            kind: u8,
            found: Option<&Path>,
        ) -> Result<MemoEntry, &'static str> {
            use crate::statsig::StatSig;
            if found.is_none() && kind == 2 {
                return Err("not found where an mktex script may run");
            }
            let n = CString::new(name).map_err(|_| "a NUL in the name")?;
            if unsafe { flashtex_kpse_has_alias(self.k, n.as_ptr()) } != 0 {
                return Err("a fontmap alias");
            }
            // (a directory the ls-R lists under the name counts too: the
            // memo watches no file for becoming readable)
            if unsafe { flashtex_kpse_db_hazard(self.k, f, n.as_ptr(), std::ptr::null_mut()) } != 0
            {
                return Err("an ls-R entry under the name is not on disk, or has an alias");
            }
            let cwd = crate::os::cwd().map_err(|_| "no working directory")?;
            let path = self.format_path(f);
            let fc = match found {
                Some(p) => Some(
                    CString::new(p.to_string_lossy().as_bytes())
                        .map_err(|_| "a NUL in the path")?,
                ),
                None => None,
            };
            let list = unsafe {
                flashtex_kpse_search_dirs(
                    self.k,
                    f,
                    fc.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
                )
            };
            if list.is_null() {
                return Err("the directories it depends on are not known");
            }
            let mut dirs = vec![];
            unsafe {
                let mut p = list;
                while !(*p).is_null() {
                    dirs.push(CStr::from_ptr(*p).to_string_lossy().into_owned());
                    p = p.add(1);
                }
                flashtex_kpse_free_list(list);
            }
            // The names kpathsea tries: NAME, and NAME with a suffix.
            let found_dir = found.and_then(Path::parent);
            let found_base = found.and_then(Path::file_name);
            let mut sigs = Vec::with_capacity(dirs.len());
            for d in dirs {
                // (taken before the listing: a change after it is a change)
                let sig = StatSig::of(&d).ok_or("a directory is gone")?;
                tried_names_clear(&d, name, found_dir, found_base, false)?;
                sigs.push((d, sig));
            }
            Ok(MemoEntry {
                cwd,
                path,
                found: found.map(|p| p.to_path_buf()),
                dirs: sigs,
                searched: self.searched(f),
                deps: None,
            })
        }

        /// A texmf.cnf variable, expanded (`kpsewhich -var-value`).
        pub fn var_value(&mut self, var: &str) -> Option<String> {
            let v = CString::new(var).ok()?;
            take(unsafe { flashtex_kpse_var_value(self.k, v.as_ptr()) })
        }
    }

    impl KpathseaResolver {
        /// `lookup_dirs` made now, from kpathsea's state.
        fn lookup_dirs_now(
            &mut self,
            name: &str,
            format: Format,
            must_exist: Option<bool>,
            found: Option<&Path>,
        ) -> Result<LookupDirs, &'static str> {
            // (kpathsea expands variables, `~` and braces first)
            if name.is_empty() || name.contains(['$', '~', '{', '}', '!']) {
                return Err("a name kpathsea expands");
            }
            if name.contains('\0') {
                return Err("a name that is not UTF-8");
            }
            if cfg!(windows) && name.contains(['\\', ':']) {
                return Err("a Windows name");
            }
            let f = *self.formats.get(&format).ok_or("a format kpathsea lacks")?;
            // SAFETY: the live instance; the shim only reads it.
            let script = found.is_none()
                && must_exist == Some(true)
                && unsafe { flashtex_kpse_make_enabled(self.k, f) } != 0;
            if script && format != Format::Tfm {
                return Err("not found where an mktex script may run");
            }
            let (rel, base) = match name.rfind('/') {
                Some(i) => (&name[..i], &name[i + 1..]),
                None => ("", name),
            };
            if base.is_empty() {
                return Err("a name with no last component");
            }
            let c = |s: &str| CString::new(s).map_err(|_| "a NUL in the name");
            let (n, b) = (c(name)?, c(base)?);
            // SAFETY: the live instance and NUL-terminated strings; the
            // shims only read them.
            if unsafe { flashtex_kpse_has_alias(self.k, n.as_ptr()) } != 0 {
                return Err("a fontmap alias");
            }
            let mut db_dirs: *mut *mut c_char = std::ptr::null_mut();
            if unsafe { flashtex_kpse_db_hazard(self.k, f, b.as_ptr(), &mut db_dirs) } != 0 {
                return Err("an ls-R entry under the name is not on disk, or has an alias");
            }
            let db_dirs = self.list(db_dirs).unwrap_or_default();
            let mut out = LookupDirs {
                tries: self
                    .list(unsafe { flashtex_kpse_try_names(self.k, f, b.as_ptr()) })
                    .unwrap_or_default(),
                db_dirs,
                ..LookupDirs::default()
            };
            if script {
                self.mktextfm_dirs(base, &mut out)?;
            }
            if super::kpse_absolute(name) {
                // opened as given, never along the path
                out.add(if rel.is_empty() { "/" } else { rel })?;
                return Ok(out);
            }
            // The directory of the search that holds the answer: `found`'s,
            // less the name's own directories.
            let found_at = match found {
                None => None,
                Some(p) => {
                    let s = p.to_string_lossy();
                    let dir = &s[..s.rfind('/').ok_or("an answer with no directory")?];
                    let top = if rel.is_empty() {
                        dir
                    } else {
                        dir.strip_suffix(rel)
                            .and_then(|d| d.strip_suffix('/'))
                            .ok_or("an answer not under the name's directory")?
                    };
                    // (the shim compares the directory, with its slash, and
                    // looks an `ls-R` element up by the answer's own last
                    // component: `cmr12.tfm` for the TFM name `cmr12`, which
                    // kpathsea finds only with its suffix)
                    let file = &s[s.rfind('/').map_or(0, |i| i + 1)..];
                    Some(c(&format!("{top}/{file}"))?)
                }
            };
            let dirs = self
                .list(unsafe {
                    flashtex_kpse_search_dirs(
                        self.k,
                        f,
                        found_at.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
                    )
                })
                .ok_or("the directories it depends on are not known")?;
            for d in dirs {
                // kpathsea's directories end in `/`; `./` is the working one
                let d = match d.trim_end_matches('/') {
                    "" => "/".to_string(),
                    t => t.to_string(),
                };
                if rel.is_empty() {
                    out.add(&d)?;
                } else {
                    out.add(&format!("{d}/{rel}"))?;
                }
            }
            Ok(out)
        }
    }

    impl KpathseaResolver {
        /// What a TFM lookup that ran mktextfm and found nothing depends on
        /// besides its own directories: where the script's own lookups
        /// would find a source to make the font from (`mktextfm_sources`).
        /// Those names join `out`'s tries, and the `mf` and `misc fonts`
        /// directories its listed ones (the trees read through ls-R only,
        /// `!!`, change with their ls-R, which kpathsea reads once per
        /// process): while none of them shows one of the names, the script
        /// makes nothing again, so the lookup is no external effect but an
        /// input, as a lookup of a missing `.sty` is.
        fn mktextfm_dirs(&mut self, base: &str, out: &mut LookupDirs) -> Result<(), &'static str> {
            let mut names: Vec<String> = mktextfm_sources(base)
                .into_iter()
                .map(|(n, _)| n)
                .filter(|n| !out.tries.contains(n))
                .collect();
            names.sort();
            names.dedup();
            out.tries.extend(names);
            for kind in ["mf", "misc fonts"] {
                let k = CString::new(kind).expect("no NUL");
                // SAFETY: the live instance and a NUL-terminated string.
                let f = unsafe { flashtex_kpse_format(self.k, k.as_ptr()) };
                if f < 0 {
                    return Err("a format mktextfm searches is unknown");
                }
                // SAFETY: the live instance; the list is freed by `list`.
                let dirs = self
                    .list(unsafe { flashtex_kpse_search_dirs(self.k, f, std::ptr::null()) })
                    .ok_or("the directories mktextfm searches are not known")?;
                for d in dirs {
                    out.add(match d.trim_end_matches('/') {
                        "" => "/",
                        t => t,
                    })?;
                }
            }
            Ok(())
        }
    }

    /// The names mktextfm's own lookups try for the TFM `base` (its last
    /// component, as the script's `basename` takes it), each with the
    /// kpathsea format it is looked up in (`KpathseaResolver::mktextfm_dirs`):
    /// hbf2gf's subfont `.cfg` (`-t NAME`) along `misc fonts`; along `mf`,
    /// METAFONT's `input NAME` and then mktexmf's source: `b-ROOT.mf`, else
    /// by the case of TeX Live's mktexmf `cscode.mf`, `XXcodes.mf` or
    /// `ROOT.mf` (ROOT: NAME less its trailing digits; XX: its first two
    /// characters).
    fn mktextfm_sources(base: &str) -> Vec<(String, &'static str)> {
        let name = base.strip_suffix(".tfm").unwrap_or(base);
        let root = name.trim_end_matches(|c: char| c.is_ascii_digit());
        let b: Vec<char> = root.chars().collect();
        let at = |i: usize, set: &str| b.get(i).is_some_and(|c| set.contains(*c));
        let two: String = name.chars().take(2).collect();
        let sub: String = name
            .chars()
            .take(name.chars().count().saturating_sub(2))
            .collect();
        let mut out = vec![
            (format!("{name}.cfg"), "misc fonts"),
            (format!("{sub}.cfg"), "misc fonts"),
            (name.to_string(), "mf"),
            (format!("{name}.mf"), "mf"),
            (format!("b-{root}.mf"), "mf"),
        ];
        let csso = name.len() == 8
            && name.starts_with("csso12")
            && name.as_bytes()[6].is_ascii_digit()
            && b"012345".contains(&name.as_bytes()[6])
            && name.as_bytes()[7].is_ascii_digit();
        if csso {
            // (unsupported by mktexmf)
        } else if ["cs", "lcsss", "icscsc", "icstt", "ilcsss"]
            .iter()
            .any(|p| root.starts_with(p))
        {
            out.push(("cscode.mf".to_string(), "mf"));
        } else if (root.starts_with("wn") && at(2, "bcdfirstuv"))
            || (b.len() == 4
                && root.starts_with("rx")
                && at(2, "bcdfiorstuvx")
                && at(3, "bcfhilmostx"))
            || (root.starts_with('l') && at(1, "abcdhl") && at(2, "bcdfiorstuvx"))
        {
            out.push((format!("{two}codes.mf"), "mf"));
        } else {
            out.push((format!("{root}.mf"), "mf"));
        }
        out
    }

    impl FileResolver for KpathseaResolver {
        fn find(&mut self, name: &str, format: Format) -> Option<PathBuf> {
            let f = *self.formats.get(&format)?;
            let n = c_name(name)?;
            self.memo_lookup(name, f, 0, |r| {
                let p = take_path(unsafe { flashtex_kpse_find(r.k, n.as_ptr(), f) });
                (p, false)
            })
            .0
        }
        fn find_ex(
            &mut self,
            name: &str,
            format: Format,
            must_exist: bool,
        ) -> (Option<PathBuf>, bool) {
            let (Some(&f), Some(n)) = (self.formats.get(&format), c_name(name)) else {
                return (None, false);
            };
            self.memo_lookup(name, f, 1 + must_exist as u8, |r| {
                let mut made: c_int = 0;
                let p = take_path(unsafe {
                    flashtex_kpse_find_ex(r.k, n.as_ptr(), f, must_exist as c_int, &mut made)
                });
                (p, made != 0)
            })
        }
        fn find_again(&mut self, name: &str, format: Format, must_exist: bool) -> Option<PathBuf> {
            let (Some(&f), Some(n)) = (self.formats.get(&format), c_name(name)) else {
                return None;
            };
            // SAFETY (all four calls): the live instance and NUL-terminated
            // strings; the shims only read them.
            if format != Format::Tfm
                || !must_exist
                || unsafe { flashtex_kpse_make_enabled(self.k, f) } == 0
            {
                return self.find_ex(name, format, must_exist).0;
            }
            if let Some(p) =
                take_path(unsafe { flashtex_kpse_find_unmade(self.k, n.as_ptr(), f, 1) })
            {
                return Some(p);
            }
            let base = name.rsplit('/').next().unwrap_or(name);
            let source = mktextfm_sources(base).into_iter().any(|(s, kind)| {
                let (Ok(s), Ok(k)) = (CString::new(s), CString::new(kind)) else {
                    return true;
                };
                let sf = unsafe { flashtex_kpse_format(self.k, k.as_ptr()) };
                sf < 0
                    || take_path(unsafe { flashtex_kpse_find_unmade(self.k, s.as_ptr(), sf, 1) })
                        .is_some()
            });
            if source {
                // the script may make it now: run it, as the run would
                self.find_ex(name, format, must_exist).0
            } else {
                None
            }
        }
        fn find_on_path(
            &mut self,
            name: &str,
            format: Format,
            must_exist: bool,
            raw: Option<&str>,
        ) -> Option<Option<PathBuf>> {
            let f = *self.formats.get(&format)?;
            let n = c_name(name)?;
            let raw = match raw {
                Some(r) => Some(CString::new(r).ok()?),
                None => None,
            };
            let p = raw.as_ref().map_or(std::ptr::null(), |r| r.as_ptr());
            // SAFETY: `self.k` is the live kpathsea instance; the strings
            // are NUL-terminated (or null, which the shim checks) and
            // outlive the call, which restores the instance's own path.
            let found = take_path(unsafe {
                flashtex_kpse_find_on_path(self.k, n.as_ptr(), f, must_exist as c_int, p)
            });
            Some(found)
        }
        fn cnf_value(&mut self, var: &str) -> Option<String> {
            let v = CString::new(var).ok()?;
            // SAFETY: as above.
            take(unsafe { flashtex_kpse_cnf_value(self.k, v.as_ptr()) })
        }
        fn run_starts(&mut self) {
            // SAFETY: the live instance or null, which the shim checks.
            unsafe { flashtex_kpse_close_missfont(self.k) }
        }
        fn missfont_notes(&mut self) -> Option<Vec<u8>> {
            let (mut len, mut lost): (usize, c_int) = (0, 0);
            // SAFETY: the shim hands over a malloc'd buffer of `len` bytes,
            // or null.
            let p = unsafe { flashtex_kpse_missfont_take(self.k, &mut len, &mut lost) };
            let mut v = Vec::new();
            if !p.is_null() {
                v.extend_from_slice(unsafe { std::slice::from_raw_parts(p as *const u8, len) });
                unsafe { flashtex_kpse_free(p as *mut c_void) };
            }
            (lost == 0).then_some(v)
        }
        fn missfont_run(&mut self) {
            // SAFETY: the shim keeps its own state; `k` is not read.
            unsafe { flashtex_kpse_missfont_run(self.k) }
        }
        fn settle_missfont(&mut self, notes: &[u8]) -> bool {
            if self.k.is_null() {
                return true;
            }
            // SAFETY: the live instance and `notes.len()` readable bytes.
            unsafe {
                flashtex_kpse_missfont_settle(self.k, notes.as_ptr() as *const c_char, notes.len())
                    == 0
            }
        }
        fn refresh_disk_dirs(&mut self) {
            use crate::statsig::StatSig;
            self.memo.last = None;
            // (the same formats, whose expansions kpathsea keeps until it is
            // told to forget them, below)
            let formats = self.disk.0.len();
            if let Some((a, n)) = &self.disk_asked {
                if *n == formats && a.holds() {
                    return;
                }
            }
            // (signatures taken before anything below lists or walks)
            let recording = crate::fswatch::record();
            let now = self.disk_dirs_now();
            let asked = recording.finish().filter(|a| !a.racy);
            let old = std::mem::take(&mut self.disk.1);
            // A racy signature (taken within its directory's time-stamp
            // tick) equals nothing, so a racy directory is listed instead:
            // kpathsea's expansion still holds while what the expansion
            // reads of it (`subdirs`), listed after a fresh signature, is
            // what it was when listed before kpathsea walked it, or at a
            // check since (TITLE-WARMUP). Each listing is kept with the
            // signature taken just before it.
            let mut changed = !old.is_empty() && now.len() != old.len();
            if changed && std::env::var_os("FLASHTEX_LOOKUP_MEMO_DEBUG").is_some() {
                eprintln!("[memo] directories {} -> {}", old.len(), now.len());
            }
            let mut next = Vec::with_capacity(now.len());
            let mut as_kept = true;
            if !changed {
                for (i, (dir, sig)) in now.iter().cloned().enumerate() {
                    let Some(o) = old.get(i) else {
                        as_kept = false;
                        // The first check: kpathsea walked these before
                        // their signatures were taken, so no listing is
                        // trusted for them (one taken now could already
                        // show a change the walk missed); a later change of
                        // signature forgets, as before.
                        next.push(DiskDir {
                            dir,
                            sig,
                            subdirs: None,
                        });
                        continue;
                    };
                    let subdirs = if o.dir != dir {
                        None
                    } else if sig == o.sig {
                        // (unchanged since `o.sig`, which `o.subdirs`
                        // was listed after; or still not there)
                        Some(o.subdirs.clone())
                    } else if sig.is_some() && o.subdirs.is_some() {
                        as_kept = false;
                        let l = subdirs(&dir);
                        (l.is_some() && l == o.subdirs).then_some(l)
                    } else {
                        None
                    };
                    let Some(subdirs) = subdirs else {
                        if std::env::var_os("FLASHTEX_LOOKUP_MEMO_DEBUG").is_some() {
                            eprintln!(
                                "[memo] {dir} changed ({:?} -> {sig:?}, listed: {})",
                                o.sig,
                                o.subdirs.is_some()
                            );
                        }
                        changed = true;
                        break;
                    };
                    next.push(DiskDir { dir, sig, subdirs });
                }
            }
            if changed {
                // The racy directories known now are listed before kpathsea
                // walks them again (their signatures, `now`, before that):
                // a change the walk then sees or misses differs from this
                // listing, so the next check forgets again.
                let before: HashMap<String, (Option<StatSig>, Option<Subdirs>)> = now
                    .into_iter()
                    .map(|(dir, sig)| {
                        let l = sig.filter(|s| s.racy).and_then(|_| subdirs(&dir));
                        (dir, (sig, l))
                    })
                    .collect();
                // SAFETY: the live instance.
                unsafe { flashtex_kpse_forget_disk_dirs(self.k) };
                // (a memo entry whose directories are not the ones kpathsea
                // expands the path to again is checked by signature alone)
                self.searched.clear();
                DISK_FORGETS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                next = self
                    .disk_dirs_now()
                    .into_iter()
                    .map(|(dir, sig)| match before.get(&dir) {
                        Some((sig, subdirs)) => DiskDir {
                            sig: *sig,
                            subdirs: subdirs.clone(),
                            dir,
                        },
                        // (first seen in this walk: as at the first check)
                        None => DiskDir {
                            dir,
                            sig,
                            subdirs: None,
                        },
                    })
                    .collect();
            }
            self.disk.1 = next;
            self.disk_asked = asked.filter(|_| as_kept && !changed).map(|a| (a, formats));
        }
        fn memo_off(&mut self) {
            self.memo = Memo {
                off: Some(true),
                ..Memo::default()
            };
        }
        fn defer_memo(&mut self, on: bool) {
            if on {
                self.memo.deferred.get_or_insert_with(Default::default);
                return;
            }
            let Some((keys, _)) = self.memo.deferred.take() else {
                return;
            };
            let t0 = std::time::Instant::now();
            let n = keys.len();
            // kpathsea's expansion of a `//` element is the one cached at
            // the compile's start, while an entry made now signs the
            // directories as they are now: a subdirectory made during the
            // span would be in the parent's signature but not searched, and
            // the entry would keep answering without it. So the expansion
            // is brought up to date first, as at a compile's start.
            if n > 0 {
                self.refresh_disk_dirs();
            }
            for (name, f, kind) in keys {
                let Ok(n) = CString::new(name.as_str()) else {
                    continue;
                };
                // (`must_exist` off: no mktex script runs; see `Memo`)
                let k = self.k;
                let _ = self.memo_lookup(&name, f, kind, |_| {
                    let p = take(unsafe {
                        if kind == 0 {
                            flashtex_kpse_find(k, n.as_ptr(), f)
                        } else {
                            let mut made: c_int = 0;
                            flashtex_kpse_find_ex(k, n.as_ptr(), f, 0, &mut made)
                        }
                    });
                    (p.map(PathBuf::from), false)
                });
            }
            self.memo.last = None;
            if std::env::var_os("FLASHTEX_LOOKUP_MEMO_DEBUG").is_some() {
                eprintln!(
                    "[memo] deferred: {n} lookups remembered in {:?}",
                    t0.elapsed()
                );
            }
        }
        fn lookup_dirs(
            &mut self,
            name: &str,
            format: Format,
            must_exist: Option<bool>,
            found: Option<&Path>,
        ) -> Result<LookupDirs, &'static str> {
            // Right after the lookup a memo entry answered or was made for,
            // with its answer: the entry's (see `MemoEntry::deps`).
            let last = self.memo.last.take();
            let key = self.formats.get(&format).map(|&f| {
                let kind = must_exist.map_or(0, |m| 1 + m as u8);
                (name.to_string(), f, kind)
            });
            let mine = last.is_some() && last == key;
            if mine {
                if let Some(e) = key.as_ref().and_then(|k| self.memo.entries.get(k)) {
                    if let (true, Some(d)) = (e.found.as_deref() == found, &e.deps) {
                        DEPS_HITS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        return d.clone();
                    }
                }
            }
            let d = self.lookup_dirs_now(name, format, must_exist, found);
            if mine {
                if let Some(e) = key.as_ref().and_then(|k| self.memo.entries.get_mut(k)) {
                    if e.found.as_deref() == found {
                        e.deps = Some(d.clone());
                    }
                }
            }
            d
        }
        fn find_all(&mut self, name: &str, format: Format) -> Vec<PathBuf> {
            let (Some(&f), Ok(n)) = (self.formats.get(&format), CString::new(name)) else {
                return vec![];
            };
            let list = unsafe { flashtex_kpse_find_all(self.k, n.as_ptr(), f) };
            let mut out = vec![];
            if list.is_null() {
                return out;
            }
            // SAFETY: a NULL-terminated array of NUL-terminated strings,
            // freed once below.
            unsafe {
                let mut p = list;
                while !(*p).is_null() {
                    out.push(PathBuf::from(
                        CStr::from_ptr(*p).to_string_lossy().into_owned(),
                    ));
                    p = p.add(1);
                }
                flashtex_kpse_free_list(list);
            }
            out
        }
        fn describe(&self) -> String {
            self.what.clone()
        }
        fn config_var(&mut self, var: &str) -> Option<String> {
            self.var_value(var)
        }
        fn config_var_for(&mut self, var: &str, prog: &str) -> Option<String> {
            let v = CString::new(var).ok()?;
            let p = CString::new(prog).ok()?;
            // SAFETY: `self.k` is the live kpathsea instance; both strings
            // are NUL-terminated and outlive the call, which restores the
            // instance's program name before it returns.
            take(unsafe { flashtex_kpse_var_value_prog(self.k, v.as_ptr(), p.as_ptr()) })
        }
        fn name_ok(&mut self, name: &str, write: bool) -> bool {
            let Some(n) = c_name(name) else {
                return false;
            };
            unsafe { flashtex_kpse_name_ok(self.k, n.as_ptr(), write as c_int) != 0 }
        }
        fn name_ok_as(&mut self, name: &str, write: bool, invocation: &str) -> bool {
            let (Some(n), Ok(i)) = (c_name(name), CString::new(invocation)) else {
                return self.name_ok(name, write);
            };
            // SAFETY: `self.k` is the live kpathsea instance; `n` and `i`
            // are NUL-terminated strings that outlive the call, which puts
            // the instance's own invocation name back before it returns.
            unsafe { flashtex_kpse_name_ok_as(self.k, n.as_ptr(), write as c_int, i.as_ptr()) != 0 }
        }
        fn name_ok_silent(&mut self, name: &str, write: bool) -> bool {
            let Some(n) = c_name(name) else {
                return false;
            };
            // SAFETY: `self.k` is the live kpathsea instance and `n` a
            // NUL-terminated string that outlives the call.
            unsafe { flashtex_kpse_name_ok_silent(self.k, n.as_ptr(), write as c_int) != 0 }
        }
        fn set_make_tex_discard_errors(&mut self, discard: bool) {
            // SAFETY: `self.k` is the live kpathsea instance or null (an
            // instance not started yet); the shim writes through it only
            // when it is not null, and keeps the flag for the instance
            // `flashtex_kpse_new` starts later.
            unsafe { flashtex_kpse_set_make_tex_discard_errors(self.k, discard as c_int) }
        }
        fn init_pk(&mut self, prefix: &str, dpi: u32, mode: Option<&[u8]>) {
            let p = CString::new(prefix).unwrap_or_default();
            let m = mode.map(|m| CString::new(m.split(|&b| b == 0).next().unwrap_or(b"")).unwrap());
            // SAFETY: NUL-terminated strings (or NULL for no mode) that
            // outlive the call; kpathsea copies what it keeps.
            unsafe {
                flashtex_kpse_init_pk(
                    self.k,
                    p.as_ptr(),
                    dpi,
                    m.as_ref().map_or(std::ptr::null(), |m| m.as_ptr()),
                )
            }
        }
        fn find_pk(&mut self, name: &str, dpi: u32, make: bool) -> Option<super::PkGlyph> {
            let n = CString::new(name).ok()?;
            let (mut rn, mut rd, mut made): (*mut c_char, std::ffi::c_uint, c_int) =
                (std::ptr::null_mut(), 0, 0);
            // SAFETY: the out-pointers are valid; the returned strings are
            // malloc'd (or NULL) and freed by `take`.
            let p = take(unsafe {
                flashtex_kpse_find_pk(
                    self.k,
                    n.as_ptr(),
                    dpi,
                    make as c_int,
                    &mut rn,
                    &mut rd,
                    &mut made,
                )
            })?;
            let rname = if rn.is_null() {
                vec![]
            } else {
                let b = unsafe { CStr::from_ptr(rn) }.to_bytes().to_vec();
                unsafe { flashtex_kpse_free(rn as *mut c_void) };
                b
            };
            Some(super::PkGlyph {
                path: PathBuf::from(p),
                name: rname,
                dpi: rd,
                made: made != 0,
            })
        }
    }
}

/// `shell_escape_commands` of TeX Live 2026's texmf.cnf
/// (third_party/pdftex/regression/texk/kpathsea/texmf.cnf), for resolvers
/// without a texmf.cnf of their own.
pub const TEXLIVE_SHELL_ESCAPE_COMMANDS: &str = "bibtex,bibtex8,extractbb,gregorio,kpsewhich,\
l3sys-query,latexminted,makeindex,memoize-extract.pl,memoize-extract.py,repstopdf,r-mpost,\
texosquery-jre8,";

/// Why a run cannot start for want of TeX files, found before TeX runs
/// ([`setup_problem`]); [`SetupProblem::message`] says what to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupProblem {
    /// No TeX Live and no bundle configured.
    NoTexFiles,
    /// A `flashtex-bundle.lock` bundle, not in the cache, that the user has
    /// not agreed to download.
    NoConsent,
    /// Offline (`FLASHTEX_BUNDLE_OFFLINE`) with the bundle not in the cache.
    OfflineUncached,
}

impl SetupProblem {
    /// One actionable message, for the CLI's stderr and the host's HELLO.
    pub fn message(self) -> &'static str {
        match self {
            SetupProblem::NoTexFiles => {
                "flashtex: no TeX Live installation was found and no FlashTeX TeX bundle is set up, \
so there are no TeX files (pdflatex.fmt and the rest) to typeset with. Either: \
in the FlashTeX app, choose \"Download TeX Files\" and click Download; \
on the command line, set FLASHTEX_BUNDLE_URL and FLASHTEX_BUNDLE_DIGEST to a bundle \
(or FLASHTEX_BUNDLE_LOCK to a flashtex-bundle.lock) and FLASHTEX_BUNDLE_ALLOW_FETCH=1; \
or install TeX Live (MacTeX on macOS)."
            }
            SetupProblem::NoConsent => {
                "flashtex: no TeX Live installation was found, and the FlashTeX TeX bundle \
(flashtex-bundle.lock) has not been downloaded because downloading it has not been allowed. \
In the FlashTeX app, choose \"Download TeX Files\" and click Download; \
on the command line, set FLASHTEX_BUNDLE_ALLOW_FETCH=1 (and unset FLASHTEX_BUNDLE_OFFLINE); \
or install TeX Live (MacTeX on macOS)."
            }
            SetupProblem::OfflineUncached => {
                "flashtex: no TeX Live installation was found, and the FlashTeX TeX bundle is not \
in the cache while offline mode (FLASHTEX_BUNDLE_OFFLINE) is on. Connect to the network and \
run once with FLASHTEX_BUNDLE_OFFLINE unset so the bundle is downloaded, \
point FLASHTEX_BUNDLE_CACHE_DIR at a cache that holds it, or install TeX Live (MacTeX on macOS)."
            }
        }
    }
}

/// The [`SetupProblem`] of this process, if a run with the default resolver
/// cannot start: no TeX Live, and the bundle unconfigured, not agreed to, or
/// offline and uncached. None with TeX Live, or another `FLASHTEX_RESOLVER`.
pub fn setup_problem() -> Option<SetupProblem> {
    let which = std::env::var("FLASHTEX_RESOLVER").unwrap_or_default();
    if !(which.is_empty() || which == "kpathsea") || find_texlive_bin().is_some() {
        return None;
    }
    #[cfg(all(feature = "distribution", not(feature = "tex82")))]
    return crate::bundle::setup_problem_with(
        &|k| std::env::var(k).ok(),
        &crate::bundle::lock_candidates(),
        crate::bundle::default_cache_dir().as_deref(),
    );
    #[allow(unreachable_code)]
    Some(SetupProblem::NoTexFiles)
}

/// The fetched bundle of `FLASHTEX_BUNDLE_DIGEST` (src/bundle/), if one is
/// configured; a bundle that cannot be opened is reported, and then there
/// is none.
#[cfg(feature = "kpathsea")]
fn fetched_bundle(progname: &str, engine: &str) -> Option<Box<dyn FileResolver>> {
    #[cfg(all(feature = "distribution", not(feature = "tex82")))]
    match crate::bundle::BundleResolver::from_env(progname, engine)? {
        Ok(r) => return Some(Box::new(r)),
        Err(e) => {
            match setup_problem() {
                Some(p) => eprintln!("{}", p.message()),
                None => eprintln!("flashtex: bundle: {e}"),
            }
            return None;
        }
    }
    #[allow(unreachable_code)]
    {
        let _ = (progname, engine);
        None
    }
}

/// The process's resolver, per the table in the module documentation.
/// `progname` is kpathsea's program name (`tex` for the TeX82 engine,
/// `pdflatex` once pdftex.web is in).
pub fn default_resolver(progname: &str, engine: &str) -> Box<dyn FileResolver> {
    let which = std::env::var("FLASHTEX_RESOLVER").unwrap_or_default();
    #[cfg(feature = "kpathsea")]
    {
        if which == "kpathsea-self" {
            return Box::new(KpathseaResolver::for_self(progname, engine));
        }
        if which == "bundle" {
            if let Some(r) = fetched_bundle(progname, engine) {
                return r;
            }
            if let Some(d) = std::env::var_os("FLASHTEX_BUNDLE") {
                return Box::new(KpathseaResolver::for_bundle(
                    Path::new(&d),
                    progname,
                    engine,
                ));
            }
        }
        if which.is_empty() || which == "kpathsea" {
            if let Some(bin) = find_texlive_bin() {
                return Box::new(KpathseaResolver::for_texlive(&bin, progname, engine));
            }
            // No TeX Live: the bundle, if one is configured (DESIGN.md 4.4).
            if let Some(r) = fetched_bundle(progname, engine) {
                return r;
            }
            // Neither: say what to do before TeX fails to find its format.
            if setup_problem() == Some(SetupProblem::NoTexFiles) {
                eprintln!("{}", SetupProblem::NoTexFiles.message());
            }
        }
    }
    let _ = (progname, engine);
    Box::new(CwdResolver {
        dot: which == "cwd-kpse",
    })
}

#[cfg(test)]
mod tests {
    use super::kpse_absolute_p;

    /// tex.ch [49.1265]'s flag reaches kpathsea whether it is set before
    /// the instance starts (a resolver made later, or one that starts
    /// kpathsea at its first lookup) or after.
    #[cfg(feature = "kpathsea")]
    #[test]
    fn mktex_discard_flag_reaches_every_instance() {
        use super::{FileResolver, Format, KpathseaResolver};
        let Some(bin) = super::find_texlive_bin() else {
            return;
        };
        let _lock = super::MKTEX_DISCARD_TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        super::set_kpathsea_make_tex_discard_errors(true);
        let mut r = KpathseaResolver::for_texlive(&bin, "pdftex", "pdftex");
        assert!(r.make_tex_discard_errors(), "a resolver made in batch mode");
        let _ = r.find("plain.tex", Format::Tex); // started now in any case
        assert!(r.make_tex_discard_errors(), "its instance once started");
        r.set_make_tex_discard_errors(false);
        assert!(!r.make_tex_discard_errors(), "the instance, set again");
        assert!(!super::kpathsea_make_tex_discard_errors(), "the next one");
    }

    /// With the memo off (a process that runs the engine once) a lookup
    /// makes no entry, and finds what it finds with the memo on.
    #[cfg(feature = "kpathsea")]
    #[test]
    fn a_lookup_with_the_memo_off_makes_no_entry() {
        use super::{FileResolver, Format, KpathseaResolver};
        let Some(bin) = super::find_texlive_bin() else {
            return;
        };
        let mut on = KpathseaResolver::for_texlive(&bin, "pdftex", "pdftex");
        on.set_memo(true);
        let mut off = KpathseaResolver::for_texlive(&bin, "pdftex", "pdftex");
        off.memo_off();
        for name in ["article.cls", "cmr10.tfm", "no-such-file-here.sty"] {
            let format = if name.ends_with(".tfm") {
                Format::Tfm
            } else {
                Format::Tex
            };
            assert_eq!(
                on.find_ex(name, format, false),
                off.find_ex(name, format, false)
            );
        }
        assert!(on.memo_len() > 0, "the memo on remembers");
        assert_eq!(off.memo_len(), 0);
    }

    /// A name kpathsea declines to give an mktex script (tex-make.c: a
    /// space, as in a system font's name that fontspec tries as a TFM) runs
    /// no script, so the lookup is no external effect: TeX Live 2026's
    /// `xetex` with `\font\x="TeX Gyre Prob3x"` prints no `Running
    /// mktextfm` and writes no missfont.log. Reported as one, it made
    /// every page checkpoint after such a lookup unusable.
    #[cfg(feature = "kpathsea")]
    #[test]
    fn a_name_kpathsea_gives_no_script_is_no_mktex_run() {
        use super::{FileResolver, Format, KpathseaResolver};
        let Some(bin) = super::find_texlive_bin() else {
            return;
        };
        let mut r = KpathseaResolver::for_texlive(&bin, "xelatex", "xetex");
        assert_eq!(
            r.find_ex("TeX Gyre Prob3x", Format::Tfm, true),
            (None, false)
        );
        assert_eq!(r.find_ex("-Prob3x", Format::Tfm, true), (None, false));
    }

    /// Instances started at the same time in several threads (two documents
    /// opened at once): each finds its own program's directory. It worked in
    /// static buffers with no lock, and kpathsea ends the process when the
    /// directory is not there.
    #[cfg(feature = "kpathsea")]
    #[test]
    fn instances_start_in_several_threads_at_once() {
        use super::{FileResolver, Format, KpathseaResolver};
        let Some(bin) = super::find_texlive_bin() else {
            return;
        };
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    for _ in 0..10 {
                        let mut r = KpathseaResolver::for_texlive(&bin, "pdflatex", "pdftex");
                        assert!(r.find("plain.tex", Format::Tex).is_some());
                    }
                });
            }
        });
    }

    /// kpathsea's case-insensitive search (pathsearch.c) knows it finds
    /// nothing, without listing the directory, only where listing finds
    /// nothing; and on a case-insensitive volume (macOS's default APFS), it
    /// knows so for an ASCII name with no entry under it in any case.
    #[cfg(all(feature = "kpathsea", unix))]
    #[test]
    fn casefold_search_skips_the_listing_only_where_it_finds_nothing() {
        use super::{FileResolver, Format, KpathseaResolver};
        let Some(bin) = super::find_texlive_bin() else {
            return;
        };
        let mut r = KpathseaResolver::for_texlive(&bin, "pdflatex", "pdftex");
        let _ = r.find("plain.tex", Format::Tex); // (the instance started)
        let d = std::env::temp_dir().join(format!("flashtex-casefold-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("Sub.sty")).unwrap();
        std::fs::write(d.join("Exact.sty"), "").unwrap();
        std::fs::write(d.join("caf\u{e9}.sty"), "").unwrap();
        std::os::unix::fs::symlink(d.join("nowhere"), d.join("Dangling.sty")).unwrap();
        let ci = std::fs::metadata(d.join("EXACT.STY")).is_ok();
        let at = |n: &str| format!("{}/{n}", d.display());
        for (name, absent_on_ci) in [
            ("absent.sty", true),
            ("ABSENT.sty", true),
            ("exact.sty", false),
            ("Exact.sty", false),
            ("sub.sty", false),
            ("dangling.sty", false),
            ("Dangling.sty", false),
            ("caf\u{e9}.sty", false),
            ("CAF\u{c9}.sty", false),
            ("nothing-\u{e9}.sty", false),
            ("missing-dir/absent.sty", false),
        ] {
            let (absent, same) = r.casefold_probe(&at(name));
            assert!(same, "{name}: the same as by listing");
            if cfg!(target_os = "macos") && ci {
                assert_eq!(absent, absent_on_ci, "{name}: known absent");
            } else if !cfg!(target_os = "macos") {
                assert!(!absent, "{name}: listed off macOS");
            }
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// kpathsea's `kpathsea_absolute_p (kpse, name, true)` with `DOSISH`
    /// defined (Windows; config.h lines 37-42), every expectation read off
    /// third_party/kpathsea/absolute.c and c-pathch.h:
    /// - absolute.c 38: `IS_DIR_SEP (*filename)`, and c-pathch.h 38 makes
    ///   `IS_DIR_SEP` both `/` and `\` under DOSISH;
    /// - absolute.c 41: `*filename && IS_DEVICE_SEP (filename[1])`, any
    ///   first byte ("Novell allows non-alphanumeric drive letters"), with
    ///   c-pathch.h 35 `IS_DEVICE_SEP(ch) ((ch) == ':')`;
    /// - absolute.c 43-47 (WIN32): UNC names, which line 38 already covers;
    /// - absolute.c 53-62: explicitly relative, `.` then a separator, or `..`
    ///   then a separator (either separator under DOSISH).
    #[test]
    fn dosish_names_as_absolute_c_classifies_them() {
        let yes = [
            "/x",            // 38
            "\\x",           // 38: `\` is IS_DIR_SEP under DOSISH
            "C:x",           // 41: drive-relative
            "C:\\x",         // 41
            "c:/x",          // 41
            "1:x",           // 41: any first byte
            "x:",            // 41: filename[1] is `:`
            "\\\\server\\x", // 38 (and 45)
            "//server/x",    // 38 (and 46)
            "./x",           // 61
            ".\\x",          // 61: `\` is IS_DIR_SEP
            "../x",          // 62
            "..\\x",         // 62
            ".\\sub\\x",     // 61
        ];
        let no = [
            "",         // 38: *filename is NUL; 41: *filename is false
            "x",        // nothing matches
            "sub\\x",   // only the first bytes are looked at
            "sub/x",    // likewise
            ".x",       // 61: filename[1] is not a separator
            "..x",      // 62: filename[2] is not a separator
            ".",        // 61: filename[1] is NUL
            "..",       // 62: filename[2] is NUL
            "...\\x",   // 62: filename[2] is `.`
            ":x",       // 41: filename[1] is `x`
            "\u{e9}:x", // 41 looks at bytes: filename[1] is 0xA9, not `:`
        ];
        for n in yes {
            assert!(
                kpse_absolute_p(n, true),
                "DOSISH {n:?}: absolute.c: not searched"
            );
        }
        for n in no {
            assert!(
                !kpse_absolute_p(n, true),
                "DOSISH {n:?}: absolute.c: searched"
            );
        }
    }

    /// The same function without DOSISH (Unix): `IS_DIR_SEP` is `/` only
    /// (c-pathch.h 55-61) and `IS_DEVICE_SEP` is 0 (c-pathch.h 66-67). What
    /// kpsewhich does with such names is checked in tests/resolver_cwd.rs.
    #[test]
    fn unix_names_as_absolute_c_classifies_them() {
        for n in ["/x", "//x", "./x", "../x", ".//x"] {
            assert!(kpse_absolute_p(n, false), "Unix {n:?}: not searched");
        }
        for n in [
            "", "x", "sub/x", "\\x", ".\\x", "..\\x", "C:x", "C:\\x", ".x", "..x", ".",
        ] {
            assert!(!kpse_absolute_p(n, false), "Unix {n:?}: searched");
        }
    }
}
