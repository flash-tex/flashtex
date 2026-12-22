//! The optional `flashtex.toml` project manifest
//! (docs/proposals/packages-fonts-manifest.md §S2, docs/user/project-manifest.md).
//!
//! A project is the directory holding the entry document; without a
//! manifest that is all FlashTeX knows, and everything behaves exactly as
//! before this crate existed. A manifest next to (or above) the entry adds
//! what the directory cannot say by itself: which file is the entry when a
//! directory is opened, extra `texinputs` directories whose `.sty`/`.cls`/
//! `.tex`/`.bib`/`.def`/`.clo` files join the compiler's document set, where
//! output goes, the fonts and the package-resolution policy for later slices.
//!
//! Design rules, all of them deliberate:
//!
//! - **Absent is default.** [`Manifest::load`] on a missing file is
//!   [`Manifest::default()`], never an error, so no caller has to special-case
//!   "no manifest".
//! - **Unknown is a warning.** A key or section this version does not know
//!   ([`ManifestWarning`], with the dotted key path) is reported and ignored,
//!   never fatal: a manifest written for a newer FlashTeX still builds on an
//!   older one. Only TOML syntax errors are [`ManifestError::Syntax`], because
//!   nothing can be read past them. A known key of the wrong type is also a
//!   warning and takes its default.
//! - **No reads here.** `texinputs` entries are classified lexically
//!   ([`TexInputLocation`]) with the same rules as project-files'
//!   `ProjectPath` (forward slashes, no absolute paths, no `~`, no `\`/`:`/
//!   control characters, `..` pops); the *reader* (CLI, helper) opens each
//!   directory through its rooted, symlink-refusing primitive. This crate
//!   only says where a directory is and whether it is inside the project.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use toml::{Table, Value};

/// The manifest's file name, always at the project root.
pub const FILE_NAME: &str = "flashtex.toml";

/// Extensions of the files a `texinputs` directory contributes to the
/// project: what `\usepackage`/`\documentclass`/`\input`/`\bibliography`
/// and the class/package kernel (`.def`, `.clo`) can ask for. Anything else
/// in such a directory (a README, a PDF) is not a document.
pub const TEXINPUT_EXTENSIONS: &[&str] = &["sty", "cls", "tex", "bib", "def", "clo"];

/// Whether a file name is one a `texinputs` directory contributes.
pub fn is_texinput_file(name: &str) -> bool {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => TEXINPUT_EXTENSIONS.contains(&ext),
        _ => false,
    }
}

/// Where a `texinputs` directory that lies *outside* the project root is
/// presented inside the project's path space: `texinputs/<index>/<file>`,
/// `index` being the entry's position in `[project] texinputs`. Stable
/// across runs (it depends only on the manifest), never colliding with a
/// real project file unless the project has a directory literally called
/// `texinputs`, in which case that directory's own files still win because
/// the entry closure is listed before any `texinputs` file.
pub const OUTSIDE_PREFIX: &str = "texinputs";

/// `texinputs/<index>`: the virtual project directory an outside
/// `texinputs` entry is mounted at (see [`OUTSIDE_PREFIX`]).
pub fn outside_virtual_dir(index: usize) -> String {
    format!("{OUTSIDE_PREFIX}/{index}")
}

/// `[project]`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Project {
    /// The document to compile, relative to the manifest's directory.
    /// `None`: the file the user opened / named on the command line.
    pub entry: Option<String>,
    /// Extra directories searched after the project directory, in order,
    /// relative to the manifest's directory. See [`Manifest::texinputs`].
    pub texinputs: Vec<String>,
    /// Where the PDF and auxiliary files go, relative to the manifest's
    /// directory. `None`: each tool's own default (the CLI writes
    /// `<entry>.pdf` next to the entry).
    pub output: Option<String>,
    /// The document's mode (docs/design/modes/PROPOSAL.md §4.3): which
    /// engine typesets it. `None`: not set here (a `% !TEX program` line,
    /// then Classic, decide).
    pub mode: Option<Mode>,
    /// `flashtex_version`: the version a `mode = "flashtex"` project is
    /// pinned to (PROPOSAL.md §10.3); ignored in the other modes.
    pub flashtex_version: Option<String>,
}

/// `[project] mode` (PROPOSAL.md §4.3, owner rulings Q3, Q5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// pdfLaTeX-compatible (`flashtex-host`): the default.
    Classic,
    /// XeLaTeX-compatible (`flashtex-host-unicode`).
    Unicode,
    /// FlashTeX's own, not portable (PROPOSAL.md §10); needs
    /// `flashtex_version`.
    FlashTeX,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Classic => "classic",
            Mode::Unicode => "unicode",
            Mode::FlashTeX => "flashtex",
        }
    }

    pub fn parse(s: &str) -> Option<Mode> {
        Some(match s {
            "classic" => Mode::Classic,
            "unicode" => Mode::Unicode,
            "flashtex" => Mode::FlashTeX,
            _ => return None,
        })
    }
}

/// `[fonts]` — a setting, not a package (proposal §2.4). Read by S4; this
/// crate only carries the names.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Fonts {
    pub text: Option<String>,
    pub math: Option<String>,
    pub mono: Option<String>,
    pub sans: Option<String>,
}

impl Fonts {
    pub fn is_empty(&self) -> bool {
        self.text.is_none() && self.math.is_none() && self.mono.is_none() && self.sans.is_none()
    }
}

/// `[packages] source`: where unresolved packages may be fetched from
/// (proposal §2.3; the fetch itself is S3's, never this crate's).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum PackageSource {
    /// A CTAN mirror's `tex-archive` layout.
    #[default]
    Ctan,
    /// Never fetch.
    None,
    /// A registry URL.
    Url(String),
}

impl PackageSource {
    /// The TOML string form (`"ctan"`, `"none"`, or the URL).
    pub fn as_str(&self) -> &str {
        match self {
            PackageSource::Ctan => "ctan",
            PackageSource::None => "none",
            PackageSource::Url(u) => u,
        }
    }
}

/// `[packages] fetch`: what to do when `\usepackage` names something that
/// is neither in the project nor in the cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FetchPolicy {
    #[default]
    Ask,
    Always,
    Never,
}

impl FetchPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            FetchPolicy::Ask => "ask",
            FetchPolicy::Always => "always",
            FetchPolicy::Never => "never",
        }
    }
}

/// `[packages]`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Packages {
    pub source: PackageSource,
    pub fetch: FetchPolicy,
    /// Exact versions, `name = "version"`.
    pub pin: BTreeMap<String, String>,
    /// Local libraries, `name = "../dir"` (a directory with its own
    /// `[library]` manifest), relative to this manifest's directory.
    pub path: BTreeMap<String, String>,
}

/// `[library]`: present only when this directory *is* a library that other
/// projects reference through `[packages] path`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Library {
    pub name: String,
}

/// A parsed `flashtex.toml`. Every field has a default; `Manifest::default()`
/// is exactly "no manifest".
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Manifest {
    pub project: Project,
    pub fonts: Fonts,
    pub packages: Packages,
    pub library: Option<Library>,
}

/// Something the manifest said that this version does not understand, or
/// understands differently. Never fatal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestWarning {
    /// Dotted key path (`project.texinput`, `packages.pin.siunitx`, `fonts`).
    pub key: String,
    pub message: String,
    /// The 1-based line the key is written on (its table header for a
    /// section), when [`Manifest::parse`] found it in the text.
    pub line: Option<usize>,
}

impl fmt::Display for ManifestWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.key, self.message)
    }
}

/// Why a manifest could not be read at all.
#[derive(Debug)]
pub enum ManifestError {
    /// Reading the file failed for a reason other than "does not exist".
    Io(io::Error),
    /// The text is not TOML. Nothing can be salvaged past a syntax error,
    /// so this is the one case that is not a warning. `line` and `column`
    /// (1-based, the column in characters) are where the parser stopped,
    /// when it said.
    Syntax { message: String, line: Option<usize>, column: Option<usize> },
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ManifestError::Io(e) => write!(f, "cannot read {FILE_NAME}: {e}"),
            ManifestError::Syntax { message, line: Some(line), column } => {
                write!(f, "{FILE_NAME} is not valid TOML at line {line}")?;
                if let Some(column) = column {
                    write!(f, ", column {column}")?;
                }
                write!(f, ": {message}")
            }
            ManifestError::Syntax { message, .. } => write!(f, "{FILE_NAME} is not valid TOML: {message}"),
        }
    }
}

impl std::error::Error for ManifestError {}

impl From<io::Error> for ManifestError {
    fn from(e: io::Error) -> Self {
        ManifestError::Io(e)
    }
}

/// [`Manifest::parse`]'s result.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Parsed {
    pub manifest: Manifest,
    pub warnings: Vec<ManifestWarning>,
}

/// [`Manifest::load`]'s result: `found` is the file that was read, `None`
/// when there was no manifest (and `manifest` is the default).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Loaded {
    pub found: Option<PathBuf>,
    pub manifest: Manifest,
    pub warnings: Vec<ManifestWarning>,
}

/// Where one `[project] texinputs` entry points, decided lexically against
/// the manifest's directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TexInputLocation {
    /// Under the project root: the project-relative directory (`styles`,
    /// `lib/tex`). Its files keep their real project-relative paths.
    Inside(String),
    /// Above the project root, reached through leading `..` segments the
    /// user wrote explicitly (`../shared-macros`): the lexically joined
    /// directory. The reader mounts its files at
    /// [`outside_virtual_dir`]`(index)` and opens the directory through its
    /// own rooted handle, so a symlink inside it is still refused.
    Outside(PathBuf),
    /// Not a directory FlashTeX will look in — absolute, `~`, a forbidden
    /// character, the project directory itself, or above the filesystem
    /// root — with the reason. A diagnostic, never a read.
    Invalid(String),
}

/// One `[project] texinputs` entry, classified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TexInput {
    /// Position in `[project] texinputs`.
    pub index: usize,
    /// The entry as written.
    pub raw: String,
    pub location: TexInputLocation,
}

impl TexInput {
    /// The project-relative directory this entry's files are listed under:
    /// the real one for [`TexInputLocation::Inside`], `texinputs/<index>`
    /// for [`TexInputLocation::Outside`], `None` when invalid.
    pub fn project_dir(&self) -> Option<String> {
        match &self.location {
            TexInputLocation::Inside(dir) => Some(dir.clone()),
            TexInputLocation::Outside(_) => Some(outside_virtual_dir(self.index)),
            TexInputLocation::Invalid(_) => None,
        }
    }
}

/// Classifies a `texinputs` entry against `manifest_dir` (which should be
/// absolute: an `Outside` result pops it lexically). Mirrors
/// `flashtex_project_files::ProjectPath::resolve_in` for what is accepted,
/// and turns the one thing `ProjectPath` refuses — `..` past the root —
/// into `Outside` because the manifest is the user's explicit configuration.
pub fn classify_texinput(raw: &str, manifest_dir: &Path) -> TexInputLocation {
    if let Some(c) = raw.chars().find(|c| matches!(c, '\\' | ':' | '\0') || c.is_control()) {
        return TexInputLocation::Invalid(format!("contains forbidden character {c:?}"));
    }
    if raw.starts_with('/') || raw.starts_with('~') {
        return TexInputLocation::Invalid("must be relative to the manifest's directory, not absolute".into());
    }
    let mut up = 0usize;
    let mut segments: Vec<&str> = Vec::new();
    for seg in raw.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if segments.pop().is_none() {
                    up += 1;
                }
            }
            s => segments.push(s),
        }
    }
    if up == 0 {
        return if segments.is_empty() {
            TexInputLocation::Invalid("is the project directory itself, which is always searched".into())
        } else {
            TexInputLocation::Inside(segments.join("/"))
        };
    }
    let mut dir = manifest_dir.to_path_buf();
    for _ in 0..up {
        if !dir.pop() {
            return TexInputLocation::Invalid("climbs above the filesystem root".into());
        }
    }
    for s in segments {
        dir.push(s);
    }
    TexInputLocation::Outside(dir)
}

impl Manifest {
    /// Finds the manifest that governs `start_dir` (the entry's directory):
    /// `start_dir/flashtex.toml`, else the parent's, and so on. The walk
    /// stops, without looking further up, at the first directory that has
    /// a `.git` entry (a repository is the outermost plausible project, and
    /// a stray `~/flashtex.toml` must never govern a checkout beneath it)
    /// and at the filesystem root. The `.git` directory's own level is still
    /// checked, so a manifest at a repository root is found.
    pub fn locate(start_dir: &Path) -> Option<PathBuf> {
        let mut dir = start_dir.to_path_buf();
        loop {
            let candidate = dir.join(FILE_NAME);
            if candidate.is_file() {
                return Some(candidate);
            }
            // `.git` is a directory in a checkout and a file in a worktree.
            if dir.join(".git").exists() || !dir.pop() {
                return None;
            }
        }
    }

    /// Reads and parses `path`. A missing file is the default manifest
    /// with `found == None`; any other read failure is an error.
    pub fn load(path: &Path) -> Result<Loaded, ManifestError> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Loaded::default()),
            Err(e) => return Err(e.into()),
        };
        let parsed = Manifest::parse(&text)?;
        Ok(Loaded { found: Some(path.to_path_buf()), manifest: parsed.manifest, warnings: parsed.warnings })
    }

    /// Parses manifest text. Unknown keys and sections, and known keys of
    /// the wrong type, become warnings and take their defaults.
    pub fn parse(text: &str) -> Result<Parsed, ManifestError> {
        let table: Table = text.parse().map_err(|e: toml::de::Error| {
            let at = e.span().map(|r| text_position(text, r.start));
            ManifestError::Syntax { message: e.message().to_string(), line: at.map(|a| a.0), column: at.map(|a| a.1) }
        })?;
        let mut w = Walker { warnings: Vec::new() };
        let mut m = Manifest::default();
        w.unknown_keys(&table, "", &["project", "fonts", "packages", "library"]);
        if let Some(project) = w.table(&table, "project", "project") {
            w.unknown_keys(project, "project", &["entry", "texinputs", "output", "mode", "flashtex_version"]);
            m.project.entry = w.string(project, "entry", "project.entry");
            m.project.texinputs = w.string_list(project, "texinputs", "project.texinputs");
            m.project.output = w.string(project, "output", "project.output");
            if let Some(s) = w.string(project, "mode", "project.mode") {
                m.project.mode = Mode::parse(&s);
                if m.project.mode.is_none() {
                    w.warn(
                        "project.mode",
                        format!("expected \"classic\", \"unicode\" or \"flashtex\", got {s:?}; using \"classic\""),
                    );
                }
            }
            m.project.flashtex_version = w.string(project, "flashtex_version", "project.flashtex_version");
        }
        if let Some(fonts) = w.table(&table, "fonts", "fonts") {
            w.unknown_keys(fonts, "fonts", &["text", "math", "mono", "sans"]);
            m.fonts.text = w.string(fonts, "text", "fonts.text");
            m.fonts.math = w.string(fonts, "math", "fonts.math");
            m.fonts.mono = w.string(fonts, "mono", "fonts.mono");
            m.fonts.sans = w.string(fonts, "sans", "fonts.sans");
        }
        if let Some(packages) = w.table(&table, "packages", "packages") {
            w.unknown_keys(packages, "packages", &["source", "fetch", "pin", "path"]);
            if let Some(s) = w.string(packages, "source", "packages.source") {
                m.packages.source = match s.as_str() {
                    "ctan" => PackageSource::Ctan,
                    "none" => PackageSource::None,
                    url if url.contains("://") => PackageSource::Url(url.to_string()),
                    other => {
                        w.warn("packages.source", format!("expected \"ctan\", \"none\" or a URL, got {other:?}; using \"ctan\""));
                        PackageSource::Ctan
                    }
                };
            }
            if let Some(s) = w.string(packages, "fetch", "packages.fetch") {
                m.packages.fetch = match s.as_str() {
                    "ask" => FetchPolicy::Ask,
                    "always" => FetchPolicy::Always,
                    "never" => FetchPolicy::Never,
                    other => {
                        w.warn("packages.fetch", format!("expected \"ask\", \"always\" or \"never\", got {other:?}; using \"ask\""));
                        FetchPolicy::Ask
                    }
                };
            }
            m.packages.pin = w.string_map(packages, "pin", "packages.pin");
            m.packages.path = w.string_map(packages, "path", "packages.path");
        }
        if let Some(library) = w.table(&table, "library", "library") {
            w.unknown_keys(library, "library", &["name"]);
            match w.string(library, "name", "library.name") {
                Some(name) => m.library = Some(Library { name }),
                None => w.warn("library", "a [library] section needs `name`; ignoring the section".into()),
            }
        }
        let mut warnings = w.warnings;
        for warning in &mut warnings {
            warning.line = key_line(text, &warning.key);
        }
        Ok(Parsed { manifest: m, warnings })
    }

    /// The entry's path, `manifest_dir/<entry>`, when the manifest names one.
    pub fn entry_path(&self, manifest_dir: &Path) -> Option<PathBuf> {
        self.project.entry.as_deref().map(|e| manifest_dir.join(e))
    }

    /// The output directory, `manifest_dir/<output>`, when the manifest sets one.
    pub fn output_dir(&self, manifest_dir: &Path) -> Option<PathBuf> {
        self.project.output.as_deref().map(|o| manifest_dir.join(o))
    }

    /// Every `[project] texinputs` entry classified against `manifest_dir`
    /// (see [`classify_texinput`]), in manifest order.
    pub fn texinputs(&self, manifest_dir: &Path) -> Vec<TexInput> {
        self.project
            .texinputs
            .iter()
            .enumerate()
            .map(|(index, raw)| TexInput { index, raw: raw.clone(), location: classify_texinput(raw, manifest_dir) })
            .collect()
    }

    /// The manifest as TOML: every section this version knows, with the
    /// effective value of every key that has one (defaults included for
    /// `texinputs`, `source` and `fetch`, so `manifest show` is explicit).
    /// `parse(m.to_toml())` reproduces `m` exactly.
    pub fn to_toml(&self) -> String {
        let mut out = String::new();
        out.push_str("[project]\n");
        if let Some(e) = &self.project.entry {
            out.push_str(&format!("entry = {}\n", quote(e)));
        }
        out.push_str(&format!(
            "texinputs = [{}]\n",
            self.project.texinputs.iter().map(|t| quote(t)).collect::<Vec<_>>().join(", ")
        ));
        if let Some(o) = &self.project.output {
            out.push_str(&format!("output = {}\n", quote(o)));
        }
        if let Some(m) = self.project.mode {
            out.push_str(&format!("mode = {}\n", quote(m.as_str())));
        }
        if let Some(v) = &self.project.flashtex_version {
            out.push_str(&format!("flashtex_version = {}\n", quote(v)));
        }
        if !self.fonts.is_empty() {
            out.push_str("\n[fonts]\n");
            for (key, value) in [("text", &self.fonts.text), ("math", &self.fonts.math), ("mono", &self.fonts.mono), ("sans", &self.fonts.sans)] {
                if let Some(v) = value {
                    out.push_str(&format!("{key} = {}\n", quote(v)));
                }
            }
        }
        out.push_str("\n[packages]\n");
        out.push_str(&format!("source = {}\n", quote(self.packages.source.as_str())));
        out.push_str(&format!("fetch = {}\n", quote(self.packages.fetch.as_str())));
        for (key, map) in [("pin", &self.packages.pin), ("path", &self.packages.path)] {
            if !map.is_empty() {
                out.push_str(&format!(
                    "{key} = {{ {} }}\n",
                    map.iter().map(|(k, v)| format!("{} = {}", quote_key(k), quote(v))).collect::<Vec<_>>().join(", ")
                ));
            }
        }
        if let Some(l) = &self.library {
            out.push_str(&format!("\n[library]\nname = {}\n", quote(&l.name)));
        }
        out
    }

    /// The commented template `manifest init` / the editor's "Create
    /// flashtex.toml…" write: every key, its default, one line each.
    /// `entry` is the project's actual entry document.
    pub fn template(entry: &str) -> String {
        format!(
            "\
# flashtex.toml — the FlashTeX project manifest (docs/user/project-manifest.md).
# Every key is optional. Without this file FlashTeX behaves exactly as the
# defaults below describe; a key it does not know is a warning, never an error.

[project]
entry = {entry}   # the document to compile (default: the file you open)
texinputs = []    # extra directories searched after the project directory for .sty/.cls/.tex/.bib/.def/.clo, e.g. [\"styles\", \"../shared-macros\"]
# output = \"build\"  # where the PDF and auxiliary files go, relative to this file (default: next to the entry)

[fonts]   # font families by role; overrides nothing the document itself sets (\\setmainfont, \\usepackage{{lmodern}}, …)
# text = \"Latin Modern Roman\"
# math = \"Latin Modern Math\"
# mono = \"Latin Modern Mono\"
# sans = \"Latin Modern Sans\"

[packages]
source = \"ctan\"   # where a package that is not in the project or the cache may be fetched from: \"ctan\", \"none\" (never fetch) or a registry URL
fetch = \"ask\"     # when \\usepackage names such a package: \"ask\" (once per project), \"always\" or \"never\"
pin = {{}}          # exact versions, e.g. {{ siunitx = \"3.3.24\" }}
path = {{}}         # local libraries, e.g. {{ mylib = \"../mylib\" }} — a directory with its own [library] manifest

# [library]        # only when this directory *is* a library other projects reference
# name = \"mylib\"
",
            entry = quote(entry)
        )
    }

    /// `text` with its `[fonts]` table replaced by `fonts` -- the one writer
    /// the editor's Fonts sheet and the project-files helper's `set_fonts`
    /// use, so nothing else composes TOML. Everything outside the table is
    /// kept byte for byte (comments, unknown sections, key order). Inside
    /// it, the four known keys and their commented-out template
    /// placeholders (`# text = "…"`) are replaced by the keys `fonts` sets,
    /// in `text`, `math`, `mono`, `sans` order; any other line of the table
    /// (a comment, a key this version does not know) stays, after them.
    /// The header line itself is kept (with its trailing comment). Without
    /// a `[fonts]` table the new one is appended; without one and with
    /// nothing to set the text is returned unchanged. A table naming
    /// nothing is left as a bare header, which parses as the defaults.
    /// `parse(with_fonts(t, f)).fonts == f` for every `t` that parses.
    pub fn with_fonts(text: &str, fonts: &Fonts) -> String {
        const KEYS: [&str; 4] = ["text", "math", "mono", "sans"];
        let is_header = |line: &str| line.trim_start().starts_with('[');
        // A `text = …` line, or the template's `# text = …` placeholder.
        let is_known_key = |line: &str| {
            let t = line.trim_start();
            let t = t.strip_prefix('#').map_or(t, str::trim_start);
            KEYS.iter().any(|k| t.strip_prefix(k).is_some_and(|rest| rest.trim_start().starts_with('=')))
        };
        let mut new_keys = String::new();
        for (key, value) in KEYS.iter().zip([&fonts.text, &fonts.math, &fonts.mono, &fonts.sans]) {
            if let Some(v) = value {
                new_keys.push_str(&format!("{key} = {}\n", quote(v)));
            }
        }
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        let Some(start) = lines.iter().position(|l| header_name(l).as_deref() == Some("fonts")) else {
            if fonts.is_empty() {
                return text.to_string();
            }
            let mut out = text.to_string();
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            if !out.is_empty() && !out.ends_with("\n\n") {
                out.push('\n');
            }
            out.push_str("[fonts]\n");
            out.push_str(&new_keys);
            return out;
        };
        let end = lines[start + 1..].iter().position(|l| is_header(l)).map_or(lines.len(), |i| start + 1 + i);
        let mut out = String::new();
        for l in &lines[..=start] {
            out.push_str(l);
        }
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&new_keys);
        let body = &lines[start + 1..end];
        let kept: Vec<&str> = body.iter().copied().filter(|l| !is_known_key(l) && !l.trim().is_empty()).collect();
        for l in &kept {
            out.push_str(l);
        }
        if !out.ends_with('\n') {
            out.push('\n');
        }
        // One blank line before the next table when the original had one.
        if end < lines.len() && body.last().is_some_and(|l| l.trim().is_empty()) {
            out.push('\n');
        }
        for l in &lines[end..] {
            out.push_str(l);
        }
        out
    }

    /// `text` with the `[packages]` keys given replaced -- the one writer the
    /// CLI's `--write-pins`, the app's consent sheet ("remember", "never for
    /// this project") and the helper's `set_packages` use. `fetch` and `pin`
    /// are each rewritten only when `Some`; every other line of the file,
    /// the table's other keys (`source`, `path`, unknown ones), comments and
    /// order included, is kept byte for byte. A key that is present (or
    /// present as the template's commented `# pin = …` placeholder) is
    /// replaced in place, keeping a trailing `# comment` on its line; one
    /// that is absent is appended to the table; without a `[packages]`
    /// table one is appended to the file. Nothing to set returns `text`
    /// unchanged. `parse(with_packages(t, f, p)).packages` has `f`/`p`
    /// for every `t` that parses.
    pub fn with_packages(text: &str, fetch: Option<FetchPolicy>, pin: Option<&BTreeMap<String, String>>) -> String {
        let mut wanted: Vec<(&str, String)> = Vec::new();
        if let Some(f) = fetch {
            wanted.push(("fetch", quote(f.as_str())));
        }
        if let Some(p) = pin {
            let inner = p.iter().map(|(k, v)| format!("{} = {}", quote_key(k), quote(v))).collect::<Vec<_>>().join(", ");
            wanted.push(("pin", if inner.is_empty() { "{}".to_string() } else { format!("{{ {inner} }}") }));
        }
        if wanted.is_empty() {
            return text.to_string();
        }
        let is_header = |line: &str| line.trim_start().starts_with('[');
        // The key a `fetch = …` or `# fetch = …` line sets, when it is one we write.
        let key_of = |line: &str| -> Option<&'static str> {
            let t = line.trim_start();
            let t = t.strip_prefix('#').map_or(t, str::trim_start);
            ["fetch", "pin"].into_iter().find(|k| t.strip_prefix(k).is_some_and(|rest| rest.trim_start().starts_with('=')))
        };
        let render = |key: &str, value: &str, comment: &str| format!("{key} = {value}{comment}\n");
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        let Some(start) = lines.iter().position(|l| header_name(l).as_deref() == Some("packages")) else {
            let mut out = text.to_string();
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            if !out.is_empty() && !out.ends_with("\n\n") {
                out.push('\n');
            }
            out.push_str("[packages]\n");
            for (k, v) in &wanted {
                out.push_str(&render(k, v, ""));
            }
            return out;
        };
        let end = lines[start + 1..].iter().position(|l| is_header(l)).map_or(lines.len(), |i| start + 1 + i);
        let mut out = String::new();
        for l in &lines[..=start] {
            out.push_str(l);
        }
        if !out.ends_with('\n') {
            out.push('\n');
        }
        let body = &lines[start + 1..end];
        let trailing_blank = body.iter().rev().take_while(|l| l.trim().is_empty()).count();
        let mut written: Vec<&str> = Vec::new();
        for l in &body[..body.len() - trailing_blank] {
            match key_of(l).filter(|k| wanted.iter().any(|(w, _)| w == k)) {
                Some(k) if written.contains(&k) => {} // a duplicate line goes
                Some(k) => {
                    let (_, value) = wanted.iter().find(|(w, _)| *w == k).unwrap();
                    out.push_str(&render(k, value, trailing_comment(l)));
                    written.push(k);
                }
                None => out.push_str(l),
            }
        }
        if !out.ends_with('\n') {
            out.push('\n');
        }
        for (k, v) in &wanted {
            if !written.contains(k) {
                out.push_str(&render(k, v, ""));
            }
        }
        for _ in 0..trailing_blank {
            out.push('\n');
        }
        for l in &lines[end..] {
            out.push_str(l);
        }
        out
    }

    /// `text` with `[project] mode` set to `mode` -- the one writer the app's
    /// mode item ("switch to Unicode mode") uses, through the helper's
    /// `set_mode`. Every other byte is kept: a leading byte-order mark, the
    /// file's line endings (CRLF stays CRLF), comments, order, and every other
    /// key and table.
    ///
    /// - The real (uncommented) `mode = …` line of the `[project]` table is
    ///   replaced in place, keeping a trailing `# comment`; a commented
    ///   `# mode = …` line and a `mode` key of another table are left alone.
    /// - Without one, `mode = …` is added after the table's last line that is
    ///   not blank.
    /// - Without a `[project]` table: an existing root `project.mode` dotted
    ///   key is replaced; otherwise it is added after the last `project.…`
    ///   key, or a `[project]` table is appended at the end of the file.
    ///
    /// The helper parses the result and refuses it unless it reads back as
    /// the original with only `mode` changed (an inline `project = { … }`
    /// table, say).
    pub fn with_mode(text: &str, mode: Mode) -> String {
        let (bom, body) = match text.strip_prefix('\u{feff}') {
            Some(rest) => ("\u{feff}", rest),
            None => ("", text),
        };
        let nl = if body.contains("\r\n") { "\r\n" } else { "\n" };
        let value = quote(mode.as_str());
        let lines: Vec<&str> = body.split_inclusive('\n').collect();
        let is_header = |line: &str| header_name(line).is_some();
        // the key of a `key = …` line (not a comment), trimmed
        let key_of = |line: &str| -> Option<String> {
            let t = line.trim_start();
            if t.starts_with('#') || t.starts_with('[') {
                return None;
            }
            let (k, _) = t.split_once('=')?;
            Some(k.trim().to_string())
        };
        let project_key = |line: &str| -> Option<String> {
            let key = key_of(line)?;
            let (table, field) = key.split_once('.')?;
            (unquoted_key(table.trim()) == "project").then(|| unquoted_key(field.trim()).to_string())
        };
        let replace = |line: &str, key: &str| {
            let eol = if line.ends_with("\r\n") { "\r\n" } else if line.ends_with('\n') { "\n" } else { "" };
            let indent = &line[..line.len() - line.trim_start().len()];
            format!("{indent}{key} = {value}{}{eol}", trailing_comment(line.trim_end_matches(['\r', '\n'])))
        };
        let ensure_nl = |out: &mut String| {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push_str(nl);
            }
        };
        let mut out = String::from(bom);
        if let Some(start) = lines.iter().position(|l| header_name(l).as_deref() == Some("project")) {
            let end = lines[start + 1..].iter().position(|l| is_header(l)).map_or(lines.len(), |i| start + 1 + i);
            let existing = (start + 1..end).find(|&i| key_of(lines[i]).as_deref() == Some("mode"));
            let last_content = (start..end).rev().find(|&i| !lines[i].trim().is_empty()).unwrap_or(start);
            for (i, l) in lines.iter().enumerate() {
                if Some(i) == existing {
                    out.push_str(&replace(l, "mode"));
                    continue;
                }
                out.push_str(l);
                if existing.is_none() && i == last_content {
                    ensure_nl(&mut out);
                    out.push_str(&format!("mode = {value}{nl}"));
                }
            }
            return out;
        }
        let first_table = lines.iter().position(|l| is_header(l)).unwrap_or(lines.len());
        let existing = (0..first_table).find(|&i| project_key(lines[i]).as_deref() == Some("mode"));
        let dotted = (0..first_table).rev().find(|&i| project_key(lines[i]).is_some());
        if let Some(at) = dotted {
            for (i, l) in lines.iter().enumerate() {
                if Some(i) == existing {
                    out.push_str(&replace(l, "project.mode"));
                } else {
                    out.push_str(l);
                }
                if existing.is_none() && i == at {
                    ensure_nl(&mut out);
                    out.push_str(&format!("project.mode = {value}{nl}"));
                }
            }
            return out;
        }
        out.push_str(body);
        ensure_nl(&mut out);
        if !body.trim().is_empty() && !out.ends_with(&format!("{nl}{nl}")) {
            out.push_str(nl);
        }
        out.push_str(&format!("[project]{nl}mode = {value}{nl}"));
        out
    }

    /// Writes [`Manifest::template`] for `entry` at `path`, refusing to
    /// overwrite an existing file (`io::ErrorKind::AlreadyExists`).
    pub fn write_template(path: &Path, entry: &str) -> io::Result<()> {
        let mut f = OpenOptions::new().write(true).create_new(true).open(path)?;
        f.write_all(Self::template(entry).as_bytes())?;
        f.flush()
    }

    /// [`Manifest::write_template`] with the conventional `main.tex` entry.
    pub fn write_default(path: &Path) -> io::Result<()> {
        Self::write_template(path, "main.tex")
    }
}

fn header_name(line: &str) -> Option<String> {
    let t = line.trim_start();
    if !t.starts_with('[') || t.starts_with("[[") {
        return t.starts_with("[[").then(|| String::from("[["));
    }
    let close = t.find(']')?;
    Some(unquoted_key(t[1..close].trim()).to_string())
}

// Quoted TOML keys with escapes need a parser; leave them unmatched here.
fn unquoted_key(key: &str) -> &str {
    if let Some(inner) = key.strip_prefix('"').and_then(|k| k.strip_suffix('"')) {
        if !inner.contains('\\') {
            return inner;
        }
    } else if let Some(inner) = key.strip_prefix('\'').and_then(|k| k.strip_suffix('\'')) {
        return inner;
    }
    key
}

/// The `   # comment` tail of a key line (with its leading whitespace), or
/// `""`: the first `#` outside a basic string.
fn trailing_comment(line: &str) -> &str {
    let mut in_string = false;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        match c {
            '\\' if in_string => escaped = !escaped,
            '"' if !escaped => in_string = !in_string,
            '#' if !in_string => {
                let start = line[..i].trim_end().len();
                return line[start..].trim_end_matches(['\n', '\r']);
            }
            _ => escaped = false,
        }
    }
    ""
}

/// A TOML basic string literal for `s` (quotes and escapes as TOML needs).
fn quote(s: &str) -> String {
    Value::String(s.to_string()).to_string()
}

/// A TOML key: bare when it can be, quoted otherwise.
fn quote_key(k: &str) -> String {
    if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        k.to_string()
    } else {
        quote(k)
    }
}

/// The 1-based line and character column of byte `offset` in `text`.
fn text_position(text: &str, offset: usize) -> (usize, usize) {
    let mut at = offset.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    let before = &text[..at];
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    (before.matches('\n').count() + 1, before[line_start..].chars().count() + 1)
}

/// The 1-based line where the dotted `key` of a warning is written: the
/// table header that names it (`[fonts]`, `[packages.pin]`) or its
/// `key = …` line under the table that holds it (a dotted key too). A key
/// written inside an inline table or array is placed on the line of its
/// nearest written ancestor. Lexical, for pointing at a line only: quotes
/// around key parts are dropped and comment lines skipped.
fn key_line(text: &str, key: &str) -> Option<usize> {
    fn normal(path: &str) -> String {
        path.split('.').map(|p| p.trim().trim_matches('"').trim_matches('\'')).collect::<Vec<_>>().join(".")
    }
    let mut table = String::new();
    let mut nearest: Option<(usize, usize)> = None; // (depth, line)
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        let path = if line.is_empty() || line.starts_with('#') {
            continue;
        } else if let Some(header) = line.strip_prefix('[') {
            let header = header.trim_start_matches('[');
            let Some(end) = header.find(']') else { continue };
            table = normal(&header[..end]);
            table.clone()
        } else if let Some(eq) = line.find('=') {
            let k = normal(&line[..eq]);
            if table.is_empty() {
                k
            } else {
                format!("{table}.{k}")
            }
        } else {
            continue;
        };
        if path == key {
            return Some(i + 1);
        }
        if key.starts_with(&format!("{path}.")) {
            let depth = path.split('.').count();
            if nearest.is_none_or(|(d, _)| depth > d) {
                nearest = Some((depth, i + 1));
            }
        }
    }
    nearest.map(|(_, line)| line)
}

/// Reads typed values out of the parsed table, recording a warning for
/// every key that is present but not what this version expects.
struct Walker {
    warnings: Vec<ManifestWarning>,
}

impl Walker {
    fn warn(&mut self, key: &str, message: String) {
        self.warnings.push(ManifestWarning { key: key.to_string(), message, line: None });
    }

    fn dotted(prefix: &str, key: &str) -> String {
        if prefix.is_empty() {
            key.to_string()
        } else {
            format!("{prefix}.{key}")
        }
    }

    fn unknown_keys(&mut self, t: &Table, prefix: &str, known: &[&str]) {
        for key in t.keys() {
            if !known.contains(&key.as_str()) {
                let what = if prefix.is_empty() && t[key].is_table() { "section" } else { "key" };
                self.warn(&Self::dotted(prefix, key), format!("unknown {what}; ignored"));
            }
        }
    }

    fn table<'t>(&mut self, t: &'t Table, key: &str, path: &str) -> Option<&'t Table> {
        match t.get(key) {
            None => None,
            Some(Value::Table(inner)) => Some(inner),
            Some(other) => {
                self.warn(path, format!("expected a table, got {}; ignored", other.type_str()));
                None
            }
        }
    }

    fn string(&mut self, t: &Table, key: &str, path: &str) -> Option<String> {
        match t.get(key) {
            None => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(other) => {
                self.warn(path, format!("expected a string, got {}; ignored", other.type_str()));
                None
            }
        }
    }

    fn string_list(&mut self, t: &Table, key: &str, path: &str) -> Vec<String> {
        match t.get(key) {
            None => Vec::new(),
            Some(Value::Array(items)) => {
                let mut out = Vec::new();
                for (i, item) in items.iter().enumerate() {
                    match item {
                        Value::String(s) => out.push(s.clone()),
                        other => self.warn(&format!("{path}[{i}]"), format!("expected a string, got {}; ignored", other.type_str())),
                    }
                }
                out
            }
            Some(other) => {
                self.warn(path, format!("expected an array of strings, got {}; ignored", other.type_str()));
                Vec::new()
            }
        }
    }

    fn string_map(&mut self, t: &Table, key: &str, path: &str) -> BTreeMap<String, String> {
        match t.get(key) {
            None => BTreeMap::new(),
            Some(Value::Table(inner)) => {
                let mut out = BTreeMap::new();
                for (k, v) in inner {
                    match v {
                        Value::String(s) => {
                            out.insert(k.clone(), s.clone());
                        }
                        other => self.warn(&Self::dotted(path, k), format!("expected a string, got {}; ignored", other.type_str())),
                    }
                }
                out
            }
            Some(other) => {
                self.warn(path, format!("expected a table of strings, got {}; ignored", other.type_str()));
                BTreeMap::new()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: &str = r#"
[project]
entry = "paper/main.tex"
texinputs = ["styles", "../shared-macros"]
output = "build"

[fonts]
text = "Libertinus Serif"
math = "Libertinus Math"
mono = "JetBrains Mono"
sans = "Inter"

[packages]
source = "ctan"
fetch = "never"
pin = { siunitx = "3.3.24", tikz = "3.1.10" }
path = { mylib = "../mylib" }

[library]
name = "mylib"
"#;

    fn tmp(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("flashtex-manifest-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn parses_every_section() {
        let p = Manifest::parse(FULL).unwrap();
        assert!(p.warnings.is_empty(), "{:?}", p.warnings);
        let m = p.manifest;
        assert_eq!(m.project.entry.as_deref(), Some("paper/main.tex"));
        assert_eq!(m.project.texinputs, vec!["styles", "../shared-macros"]);
        assert_eq!(m.project.output.as_deref(), Some("build"));
        assert_eq!(m.fonts.text.as_deref(), Some("Libertinus Serif"));
        assert_eq!(m.fonts.sans.as_deref(), Some("Inter"));
        assert_eq!(m.packages.source, PackageSource::Ctan);
        assert_eq!(m.packages.fetch, FetchPolicy::Never);
        assert_eq!(m.packages.pin.get("siunitx").map(String::as_str), Some("3.3.24"));
        assert_eq!(m.packages.pin.len(), 2);
        assert_eq!(m.packages.path.get("mylib").map(String::as_str), Some("../mylib"));
        assert_eq!(m.library, Some(Library { name: "mylib".into() }));
    }

    #[test]
    fn empty_text_is_the_default_and_so_is_a_missing_file() {
        assert_eq!(Manifest::parse("").unwrap(), Parsed::default());
        let d = tmp("missing");
        let loaded = Manifest::load(&d.join(FILE_NAME)).unwrap();
        assert_eq!(loaded, Loaded::default());
        assert_eq!(loaded.manifest, Manifest::default());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn unknown_keys_and_sections_warn_with_their_path_and_never_fail() {
        let p = Manifest::parse(
            "top = 1\n[project]\nentry = \"m.tex\"\ntexinput = [\"s\"]\n[fonts]\nserif = \"x\"\n[build]\njobs = 3\n[packages]\npin = { a = 1, b = \"2\" }\n",
        )
        .unwrap();
        let keys: Vec<&str> = p.warnings.iter().map(|w| w.key.as_str()).collect();
        // Top-level unknowns first, in key order (the table is sorted), then
        // each known section's in the order the sections are read.
        assert_eq!(keys, vec!["build", "top", "project.texinput", "fonts.serif", "packages.pin.a"], "{:?}", p.warnings);
        assert!(p.warnings[0].message.contains("unknown section"));
        assert!(p.warnings[1].message.contains("unknown key"));
        assert!(p.warnings[2].message.contains("unknown key"));
        assert_eq!(p.manifest.project.entry.as_deref(), Some("m.tex"));
        assert_eq!(p.manifest.packages.pin.get("b").map(String::as_str), Some("2"));
        assert!(!p.manifest.packages.pin.contains_key("a"));
    }

    #[test]
    fn wrong_types_and_bad_enum_values_warn_and_take_defaults() {
        let p = Manifest::parse(
            "[project]\nentry = 3\ntexinputs = \"styles\"\n[packages]\nsource = \"ftp\"\nfetch = \"maybe\"\n[library]\nname = 1\n",
        )
        .unwrap();
        let keys: Vec<&str> = p.warnings.iter().map(|w| w.key.as_str()).collect();
        assert_eq!(keys, vec!["project.entry", "project.texinputs", "packages.source", "packages.fetch", "library.name", "library"]);
        assert_eq!(p.manifest, Manifest::default());
        let url = Manifest::parse("[packages]\nsource = \"https://mirror.example/tex-archive\"\n").unwrap();
        assert!(url.warnings.is_empty());
        assert_eq!(url.manifest.packages.source, PackageSource::Url("https://mirror.example/tex-archive".into()));
    }

    #[test]
    fn syntax_errors_are_errors() {
        match Manifest::parse("[project\nentry = ") {
            Err(ManifestError::Syntax { .. }) => {}
            other => panic!("expected a syntax error, got {other:?}"),
        }
    }

    #[test]
    fn syntax_errors_and_warnings_name_their_line() {
        // An unterminated string on line 3 (#2820): the error says where.
        let e = Manifest::parse("[project]\nmode = \"unicode\"\nxyz = \"oops\n").unwrap_err();
        match &e {
            ManifestError::Syntax { line, column, .. } => {
                assert_eq!(*line, Some(3));
                assert!(column.is_some());
            }
            other => panic!("expected a syntax error, got {other:?}"),
        }
        assert!(e.to_string().starts_with("flashtex.toml is not valid TOML at line 3, column "), "{e}");
        // Each warning is placed on its key's line, a section on its header.
        let p = Manifest::parse("# c\n[project]\nmode = \"unicode\"\nbogus = 1\n\n[fonts]\nserif = \"X\"\n[extra]\nk = 1\n").unwrap();
        let lines: Vec<(&str, Option<usize>)> = p.warnings.iter().map(|w| (w.key.as_str(), w.line)).collect();
        assert!(lines.contains(&("project.bogus", Some(4))), "{lines:?}");
        assert!(lines.contains(&("fonts.serif", Some(7))), "{lines:?}");
        assert!(lines.contains(&("extra", Some(8))), "{lines:?}");
        // Dotted and inline: a nested key without its own line takes its ancestor's.
        assert_eq!(key_line("project.bogus = 1\n", "project.bogus"), Some(1));
        assert_eq!(key_line("[packages]\npin = { x = 1 }\n", "packages.pin.x"), Some(2));
        assert_eq!(key_line("[a]\n", "b"), None);
    }

    #[test]
    fn template_parses_clean_and_round_trips() {
        let t = Manifest::template("paper.tex");
        let p = Manifest::parse(&t).unwrap();
        assert!(p.warnings.is_empty(), "{:?}", p.warnings);
        let mut expected = Manifest::default();
        expected.project.entry = Some("paper.tex".into());
        assert_eq!(p.manifest, expected);
        // Every key of every section is in the template, set or commented.
        for key in ["entry", "texinputs", "output", "text", "math", "mono", "sans", "source", "fetch", "pin", "path", "name"] {
            assert!(t.lines().any(|l| l.trim_start_matches("# ").starts_with(&format!("{key} = "))), "{key} missing from the template");
        }

        let full = Manifest::parse(FULL).unwrap().manifest;
        let again = Manifest::parse(&full.to_toml()).unwrap();
        assert!(again.warnings.is_empty(), "{:?}", again.warnings);
        assert_eq!(again.manifest, full);
        let dflt = Manifest::parse(&Manifest::default().to_toml()).unwrap();
        assert!(dflt.warnings.is_empty());
        assert_eq!(dflt.manifest, Manifest::default());
        // Names that need quoting survive too.
        let mut odd = Manifest::default();
        odd.packages.pin.insert("a b".into(), "1\"2".into());
        odd.fonts.text = Some("Quote \" Back\\slash".into());
        assert_eq!(Manifest::parse(&odd.to_toml()).unwrap().manifest, odd);
    }

    #[test]
    fn write_template_refuses_to_overwrite() {
        let d = tmp("write");
        let path = d.join(FILE_NAME);
        Manifest::write_default(&path).unwrap();
        let loaded = Manifest::load(&path).unwrap();
        assert_eq!(loaded.found.as_deref(), Some(path.as_path()));
        assert_eq!(loaded.manifest.project.entry.as_deref(), Some("main.tex"));
        assert_eq!(Manifest::write_template(&path, "x.tex").unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn texinputs_are_classified_and_an_escape_is_a_diagnostic_not_a_read() {
        let root = Path::new("/home/u/proj");
        let inside = |r: &str| classify_texinput(r, root);
        assert_eq!(inside("styles"), TexInputLocation::Inside("styles".into()));
        assert_eq!(inside("./lib//tex/"), TexInputLocation::Inside("lib/tex".into()));
        assert_eq!(inside("a/../styles"), TexInputLocation::Inside("styles".into()));
        assert_eq!(inside("../shared-macros"), TexInputLocation::Outside(PathBuf::from("/home/u/shared-macros")));
        assert_eq!(inside("../../x"), TexInputLocation::Outside(PathBuf::from("/home/x")));
        for (raw, why) in [
            ("/usr/share/texmf", "absolute"),
            ("~/texmf", "absolute"),
            ("a\\b", "forbidden character"),
            ("C:/texmf", "forbidden character"),
            (".", "project directory itself"),
            ("../../../../../x", "filesystem root"),
        ] {
            match inside(raw) {
                TexInputLocation::Invalid(m) => assert!(m.contains(why), "{raw}: {m}"),
                other => panic!("{raw}: expected Invalid, got {other:?}"),
            }
        }
        let mut m = Manifest::default();
        m.project.texinputs = vec!["styles".into(), "/abs".into(), "../shared".into()];
        let t = m.texinputs(root);
        assert_eq!(t.iter().map(|t| t.project_dir()).collect::<Vec<_>>(), vec![Some("styles".into()), None, Some("texinputs/2".into())]);
        assert_eq!(t[2].index, 2);
        assert!(is_texinput_file("a.sty") && is_texinput_file("b.cls") && is_texinput_file("c.def") && is_texinput_file("d.clo"));
        assert!(is_texinput_file("e.tex") && is_texinput_file("f.bib"));
        assert!(!is_texinput_file("README.md") && !is_texinput_file(".sty") && !is_texinput_file("sty"));
    }

    #[test]
    fn locate_walks_up_and_stops_at_a_git_boundary() {
        let d = tmp("locate");
        std::fs::create_dir_all(d.join("repo/paper/chapters")).unwrap();
        std::fs::create_dir_all(d.join("repo/.git")).unwrap();
        std::fs::write(d.join(FILE_NAME), "").unwrap(); // above the repo: never seen
        assert_eq!(Manifest::locate(&d.join("repo/paper/chapters")), None, "a manifest above .git must not govern the checkout");
        std::fs::write(d.join("repo").join(FILE_NAME), "").unwrap();
        assert_eq!(Manifest::locate(&d.join("repo/paper/chapters")), Some(d.join("repo").join(FILE_NAME)), "the .git level itself is checked");
        std::fs::write(d.join("repo/paper").join(FILE_NAME), "").unwrap();
        assert_eq!(Manifest::locate(&d.join("repo/paper/chapters")), Some(d.join("repo/paper").join(FILE_NAME)), "the nearest wins");
        assert_eq!(Manifest::locate(&d.join("repo/paper")), Some(d.join("repo/paper").join(FILE_NAME)));
        // A worktree's `.git` is a file; it bounds the walk the same way.
        std::fs::create_dir_all(d.join("wt/sub")).unwrap();
        std::fs::write(d.join("wt/.git"), "gitdir: elsewhere\n").unwrap();
        assert_eq!(Manifest::locate(&d.join("wt/sub")), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn with_fonts_rewrites_only_the_fonts_table_and_round_trips() {
        let fonts = Fonts { text: Some("Libertinus Serif".into()), math: None, mono: Some("JetBrains Mono".into()), sans: None };
        // The template: placeholders replaced, comments elsewhere untouched.
        let t = Manifest::with_fonts(&Manifest::template("main.tex"), &fonts);
        assert_eq!(Manifest::parse(&t).unwrap().manifest.fonts, fonts);
        assert!(t.contains("[fonts]   # font families by role"), "the header keeps its comment:\n{t}");
        assert!(t.contains("[fonts]   # font families by role; overrides nothing the document itself sets (\\setmainfont, \\usepackage{lmodern}, …)\ntext = \"Libertinus Serif\"\nmono = \"JetBrains Mono\"\n\n[packages]"), "{t}");
        assert!(!t.contains("# text = ") && !t.contains("# sans = "), "placeholders go:\n{t}");
        assert!(t.starts_with("# flashtex.toml — the FlashTeX project manifest") && t.contains("entry = \"main.tex\"   # the document") && t.contains("# [library]"), "{t}");
        // A full manifest: other sections byte-identical, unknown keys of the
        // table kept after the new ones, an existing key dropped when unset.
        let full = FULL.replace("[fonts]\n", "[fonts]\nserif = \"keep me\"   # unknown to this version\n");
        let t = Manifest::with_fonts(&full, &fonts);
        let p = Manifest::parse(&t).unwrap();
        assert_eq!(p.manifest.fonts, fonts);
        assert_eq!(p.warnings.iter().map(|w| w.key.as_str()).collect::<Vec<_>>(), vec!["fonts.serif"]);
        assert!(t.contains("[fonts]\ntext = \"Libertinus Serif\"\nmono = \"JetBrains Mono\"\nserif = \"keep me\"   # unknown to this version\n\n[packages]"), "{t}");
        let before = full.split("[fonts]").next().unwrap();
        assert!(t.starts_with(before), "everything before the table is untouched");
        let after = full.split("[packages]").nth(1).unwrap();
        assert!(t.ends_with(after), "everything after the table is untouched");
        // Nothing set: the table is emptied (a bare header) and still parses.
        let t = Manifest::with_fonts(&full, &Fonts::default());
        assert!(Manifest::parse(&t).unwrap().manifest.fonts.is_empty());
        assert!(t.contains("[fonts]\nserif = \"keep me\""), "{t}");
        // No table: appended; nothing to set and no table: unchanged.
        let bare = "[project]\nentry = \"m.tex\"";
        assert_eq!(Manifest::with_fonts(bare, &Fonts::default()), bare);
        let t = Manifest::with_fonts(bare, &fonts);
        assert_eq!(t, "[project]\nentry = \"m.tex\"\n\n[fonts]\ntext = \"Libertinus Serif\"\nmono = \"JetBrains Mono\"\n");
        assert_eq!(Manifest::parse(&t).unwrap().manifest.fonts, fonts);
        assert_eq!(Manifest::with_fonts("", &fonts), "[fonts]\ntext = \"Libertinus Serif\"\nmono = \"JetBrains Mono\"\n");
        // A name needing escapes is quoted like `to_toml` quotes it.
        let odd = Fonts { text: Some("Quote \" Back\\slash".into()), ..Fonts::default() };
        assert_eq!(Manifest::parse(&Manifest::with_fonts("", &odd)).unwrap().manifest.fonts, odd);
    }

    #[test]
    fn with_fonts_recognizes_spaced_or_quoted_table_header() {
        let fonts = Fonts { text: Some("New".into()), ..Fonts::default() };
        for header in ["[fonts ]", "[ fonts ]", "[\"fonts\"]", "['fonts']", "[ \"fonts\" ]", "[ 'fonts' ]"] {
            let before = format!("{header}\ntext = \"Old\"\n");
            assert!(Manifest::parse(&before).is_ok());
            let after = Manifest::with_fonts(&before, &fonts);
            assert_eq!(after, format!("{header}\ntext = \"New\"\n"));
            assert_eq!(Manifest::parse(&after).unwrap().manifest.fonts, fonts);
        }
    }

    #[test]
    fn with_packages_rewrites_only_the_named_keys_and_round_trips() {
        let mut pins = BTreeMap::new();
        pins.insert("siunitx".to_string(), "3.3.24".to_string());
        pins.insert("odd name".to_string(), "v\"1".to_string());
        // The template: `fetch` and `pin` replaced in place, their comments kept, the rest untouched.
        let t = Manifest::with_packages(&Manifest::template("main.tex"), Some(FetchPolicy::Never), Some(&pins));
        let p = Manifest::parse(&t).unwrap();
        assert_eq!(p.manifest.packages.fetch, FetchPolicy::Never);
        assert_eq!(p.manifest.packages.pin, pins);
        assert_eq!(p.manifest.packages.source, PackageSource::Ctan);
        assert!(t.contains("fetch = \"never\"     # when \\usepackage names such a package"), "{t}");
        assert!(t.contains("siunitx = \"3.3.24\" }          # exact versions"), "{t}");
        assert!(t.contains("source = \"ctan\"   # where a package") && t.contains("path = {}         # local libraries") && t.contains("# [library]"), "{t}");
        let before = Manifest::template("main.tex");
        assert_eq!(t.split("[packages]").next(), before.split("[packages]").next(), "everything before the table is untouched");
        // Only `fetch`: the pin line is not touched at all.
        let t = Manifest::with_packages(&before, Some(FetchPolicy::Always), None);
        assert!(t.contains("pin = {}          # exact versions"), "{t}");
        assert_eq!(Manifest::parse(&t).unwrap().manifest.packages.fetch, FetchPolicy::Always);
        // Only `pin`, on a table that lacks the key: appended to the table, before the blank line.
        let full = FULL.replace("pin = { siunitx = \"3.3.24\", tikz = \"3.1.10\" }\n", "");
        let t = Manifest::with_packages(&full, None, Some(&pins));
        let p = Manifest::parse(&t).unwrap();
        assert_eq!(p.manifest.packages.pin, pins);
        assert_eq!(p.manifest.packages.fetch, FetchPolicy::Never, "the fixture's fetch is untouched");
        assert!(t.contains("path = { mylib = \"../mylib\" }\npin = { ") && t.contains("siunitx = \"3.3.24\" }\n\n[library]"), "{t}");
        let after = full.split("[library]").nth(1).unwrap();
        assert!(t.ends_with(after));
        // Empty pins are `{}`; nothing to set is the identity; no table: appended.
        let t = Manifest::with_packages(FULL, None, Some(&BTreeMap::new()));
        assert!(t.contains("pin = {}\n") && Manifest::parse(&t).unwrap().manifest.packages.pin.is_empty(), "{t}");
        assert_eq!(Manifest::with_packages(FULL, None, None), FULL);
        let bare = "[project]\nentry = \"m.tex\"";
        let t = Manifest::with_packages(bare, Some(FetchPolicy::Never), None);
        assert_eq!(t, "[project]\nentry = \"m.tex\"\n\n[packages]\nfetch = \"never\"\n");
        assert_eq!(Manifest::parse(&t).unwrap().manifest.packages.fetch, FetchPolicy::Never);
        assert_eq!(trailing_comment("fetch = \"a # not a comment\"   # real"), "   # real");
        assert_eq!(trailing_comment("fetch = \"ask\""), "");
    }

    #[test]
    fn with_packages_recognizes_spaced_or_quoted_table_header() {
        for header in ["[packages ]", "[ packages ]", "[\"packages\"]", "['packages']", "[ \"packages\" ]", "[ 'packages' ]"] {
            let before = format!("{header}\nfetch = \"ask\"\n");
            assert!(Manifest::parse(&before).is_ok());
            let after = Manifest::with_packages(&before, Some(FetchPolicy::Never), None);
            assert_eq!(after, format!("{header}\nfetch = \"never\"\n"));
            assert_eq!(Manifest::parse(&after).unwrap().manifest.packages.fetch, FetchPolicy::Never);
        }
    }

    #[test]
    fn project_mode_is_read_and_written() {
        let p = Manifest::parse("[project]\nmode = \"unicode\"\n").unwrap();
        assert_eq!(p.manifest.project.mode, Some(Mode::Unicode));
        assert!(p.warnings.is_empty());
        let again = Manifest::parse(&p.manifest.to_toml()).unwrap();
        assert_eq!(again.manifest, p.manifest);
        let p = Manifest::parse("[project]\nmode = \"lualatex\"\n").unwrap();
        assert_eq!(p.manifest.project.mode, None);
        assert_eq!(p.warnings[0].key, "project.mode");
        let p = Manifest::parse("[project]\nmode = \"flashtex\"\nflashtex_version = \"1.0\"\n").unwrap();
        assert_eq!(p.manifest.project.mode, Some(Mode::FlashTeX));
        assert_eq!(p.manifest.project.flashtex_version.as_deref(), Some("1.0"));
    }

    /// `with_mode(t, m)` reads back as `t` with only the mode set.
    fn check_with_mode(t: &str, m: Mode) -> String {
        let w = Manifest::with_mode(t, m);
        let mut want = Manifest::parse(t).unwrap().manifest;
        want.project.mode = Some(m);
        assert_eq!(Manifest::parse(&w).unwrap().manifest, want, "{w:?}");
        w
    }

    #[test]
    fn with_mode_sets_the_key_and_keeps_the_rest() {
        // no [project]: appended at the end, the keys before the first table stay where they are
        let t = "[fonts]\ntext = \"X\"\n";
        assert_eq!(check_with_mode(t, Mode::Unicode), "[fonts]\ntext = \"X\"\n\n[project]\nmode = \"unicode\"\n");
        // dotted keys at the root: project.mode beside them (a [project] header would be invalid)
        let t = "project.entry = \"a.tex\"\n\n[fonts]\ntext = \"X\"\n";
        assert_eq!(
            check_with_mode(t, Mode::Unicode),
            "project.entry = \"a.tex\"\nproject.mode = \"unicode\"\n\n[fonts]\ntext = \"X\"\n"
        );
        // replaced in place, comment kept; the other keys and tables untouched
        let t = "# mine\n[project]\nentry = \"a.tex\"\nmode = \"classic\" # chosen\n\n[fonts]\nmath = \"Y\"\n";
        assert_eq!(
            check_with_mode(t, Mode::Unicode),
            "# mine\n[project]\nentry = \"a.tex\"\nmode = \"unicode\" # chosen\n\n[fonts]\nmath = \"Y\"\n"
        );
        // added after the table's last line
        let t = "[project]\nentry = \"a.tex\"\n\n[packages]\nfetch = \"ask\"\n";
        assert_eq!(check_with_mode(t, Mode::Classic), "[project]\nentry = \"a.tex\"\nmode = \"classic\"\n\n[packages]\nfetch = \"ask\"\n");
        // the template, and an empty file
        check_with_mode(&Manifest::template("main.tex"), Mode::Unicode);
        assert_eq!(Manifest::with_mode("", Mode::Unicode), "[project]\nmode = \"unicode\"\n");
    }

    #[test]
    fn with_mode_replaces_a_dotted_project_mode() {
        let before = "project.entry = \"a.tex\"\nproject.mode = \"classic\"\n";
        assert_eq!(check_with_mode(before, Mode::Unicode), "project.entry = \"a.tex\"\nproject.mode = \"unicode\"\n");

        let before = "  project . mode = \"classic\" # chosen\r\nproject . entry = \"a.tex\"\r\n";
        assert_eq!(check_with_mode(before, Mode::Unicode), "  project.mode = \"unicode\" # chosen\r\nproject . entry = \"a.tex\"\r\n");

        let before = "project . entry = \"a.tex\"\n[fonts]\ntext = \"X\"\n";
        assert_eq!(check_with_mode(before, Mode::Unicode), "project . entry = \"a.tex\"\nproject.mode = \"unicode\"\n[fonts]\ntext = \"X\"\n");

        for key in ["project.\"mode\"", "project.'mode'", "\"project\".mode", "'project'.mode", "\"project\".'mode'", "project . \"mode\""] {
            let before = format!("{key} = \"classic\" # chosen\n");
            let after = check_with_mode(&before, Mode::Unicode);
            assert_eq!(after, "project.mode = \"unicode\" # chosen\n", "{key}");
        }
    }

    #[test]
    fn with_mode_recognizes_quoted_project_header() {
        for header in ["[\"project\"]", "['project']", "[ \"project\" ]"] {
            let before = format!("{header}\nmode = \"classic\"\n");
            let after = check_with_mode(&before, Mode::Unicode);
            assert_eq!(after, format!("{header}\nmode = \"unicode\"\n"));
        }
    }

    #[test]
    fn escaped_basic_keys_are_not_matched() {
        assert_eq!(unquoted_key(r#""mo\u0064e""#), r#""mo\u0064e""#);
        assert_eq!(header_name("[\"fon\\u0074s\"]\n").as_deref(), Some("\"fon\\u0074s\""));
    }

    #[test]
    fn with_mode_keeps_a_bom_and_crlf() {
        let t = "\u{feff}[project]\r\nentry = \"a.tex\"\r\n\r\n[fonts]\r\ntext = \"X\"\r\n";
        let w = check_with_mode(t, Mode::Unicode);
        assert_eq!(w, "\u{feff}[project]\r\nentry = \"a.tex\"\r\nmode = \"unicode\"\r\n\r\n[fonts]\r\ntext = \"X\"\r\n");
        let t = "\u{feff}[fonts]\r\ntext = \"X\"\r\n";
        assert_eq!(check_with_mode(t, Mode::Classic), "\u{feff}[fonts]\r\ntext = \"X\"\r\n\r\n[project]\r\nmode = \"classic\"\r\n");
    }

    #[test]
    fn with_mode_leaves_comments_and_other_tables_mode_keys() {
        // a commented `# mode = …` stays a comment; the real key is added
        let t = "[project]\nentry = \"a.tex\"\n# mode = \"classic\"\n";
        assert_eq!(check_with_mode(t, Mode::Unicode), "[project]\nentry = \"a.tex\"\n# mode = \"classic\"\nmode = \"unicode\"\n");
        // a `mode` key of another table is not the project's
        let t = "[project]\nentry = \"a.tex\"\n\n[library]\nname = \"x\"\nmode = \"z\"\n";
        let w = Manifest::with_mode(t, Mode::Unicode);
        assert_eq!(w, "[project]\nentry = \"a.tex\"\nmode = \"unicode\"\n\n[library]\nname = \"x\"\nmode = \"z\"\n");
        // an indented key, and `[ project ]` with spaces
        let t = "[ project ]\n  mode = \"classic\"\n";
        assert_eq!(check_with_mode(t, Mode::Unicode), "[ project ]\n  mode = \"unicode\"\n");
    }

    #[test]
    fn texinput_edge_cases() {
        let root = Path::new("/home/u/proj");
        // The project directory itself, however written.
        for raw in ["", ".", "./", "a/.."] {
            match classify_texinput(raw, root) {
                TexInputLocation::Invalid(m) => assert!(m.contains("project directory itself"), "{raw:?}: {m}"),
                other => panic!("{raw:?}: expected Invalid, got {other:?}"),
            }
        }
        // `..` mixes with real segments lexically.
        assert_eq!(classify_texinput("..", root), TexInputLocation::Outside(PathBuf::from("/home/u")));
        assert_eq!(classify_texinput("a/b/..", root), TexInputLocation::Inside("a".into()));
        assert_eq!(classify_texinput("sub/../../x", root), TexInputLocation::Outside(PathBuf::from("/home/u/x")));
        assert_eq!(classify_texinput("a/./b", root), TexInputLocation::Inside("a/b".into()));
        // Control characters and NUL are forbidden like `\` and `:`.
        for raw in ["a\tb", "a\nb", "a\0b"] {
            match classify_texinput(raw, root) {
                TexInputLocation::Invalid(m) => assert!(m.contains("forbidden character"), "{raw:?}: {m}"),
                other => panic!("{raw:?}: expected Invalid, got {other:?}"),
            }
        }
        // File names: the match is on the final extension, case-sensitively.
        assert!(is_texinput_file("archive.tar.sty"));
        for name in ["", "a.STY", "a.", "a.sty ", "Makefile"] {
            assert!(!is_texinput_file(name), "{name:?}");
        }
        assert_eq!(outside_virtual_dir(0), "texinputs/0");
        assert!(outside_virtual_dir(7).starts_with(&format!("{OUTSIDE_PREFIX}/")));
    }

    #[test]
    fn non_table_sections_warn_and_read_as_default() {
        let p = Manifest::parse("project = \"x\"\nfonts = 1\npackages = []\nlibrary = \"y\"\n").unwrap();
        let keys: Vec<&str> = p.warnings.iter().map(|w| w.key.as_str()).collect();
        assert_eq!(keys, vec!["project", "fonts", "packages", "library"], "{:?}", p.warnings);
        assert!(p.warnings.iter().all(|w| w.message.contains("expected a table")));
        assert_eq!(p.manifest, Manifest::default());
    }

    #[test]
    fn bad_collection_items_warn_with_indexed_paths() {
        let p = Manifest::parse(
            "[project]\ntexinputs = [\"ok\", 3, \"also-ok\"]\nmode = 3\nflashtex_version = 1\n[packages]\npin = \"x\"\npath = { good = \"../g\", bad = 7 }\n[library]\nversion = \"1\"\n",
        )
        .unwrap();
        let keys: Vec<&str> = p.warnings.iter().map(|w| w.key.as_str()).collect();
        assert_eq!(
            keys,
            vec![
                "project.texinputs[1]",
                "project.mode",
                "project.flashtex_version",
                "packages.pin",
                "packages.path.bad",
                "library.version",
                "library"
            ],
            "{:?}",
            p.warnings
        );
        assert_eq!(p.manifest.project.texinputs, vec!["ok", "also-ok"]);
        assert_eq!(p.manifest.packages.path.len(), 1);
        assert_eq!(p.manifest.library, None);
        // A `[packages.pin]` subtable is the same map as the inline form.
        let p = Manifest::parse("[packages.pin]\nsiunitx = \"3.3.24\"\n").unwrap();
        assert!(p.warnings.is_empty(), "{:?}", p.warnings);
        assert_eq!(p.manifest.packages.pin.get("siunitx").map(String::as_str), Some("3.3.24"));
    }

    #[test]
    fn load_reports_syntax_and_io_errors_and_keeps_warnings() {
        let d = tmp("load-err");
        let bad = d.join("bad.toml");
        std::fs::write(&bad, "[project\nentry = ").unwrap();
        match Manifest::load(&bad) {
            Err(ManifestError::Syntax { message, .. }) => assert!(!message.is_empty()),
            other => panic!("expected a syntax error, got {other:?}"),
        }
        // A directory is not a missing file: an I/O error, never the default.
        match Manifest::load(&d) {
            Err(ManifestError::Io(_)) => {}
            other => panic!("expected an I/O error, got {other:?}"),
        }
        let warned = d.join(FILE_NAME);
        std::fs::write(&warned, "[project]\nentry = \"m.tex\"\ntypo = 1\n").unwrap();
        let loaded = Manifest::load(&warned).unwrap();
        assert_eq!(loaded.found.as_deref(), Some(warned.as_path()));
        assert_eq!(loaded.manifest.project.entry.as_deref(), Some("m.tex"));
        assert_eq!(loaded.warnings.iter().map(|w| w.key.as_str()).collect::<Vec<_>>(), vec!["project.typo"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn to_toml_omits_empty_optionals_and_keeps_defaults_explicit() {
        let t = Manifest::default().to_toml();
        assert!(t.starts_with("[project]\n"), "{t}");
        for line in ["texinputs = []", "source = \"ctan\"", "fetch = \"ask\""] {
            assert!(t.contains(line), "{line} missing:\n{t}");
        }
        for absent in ["[fonts]", "[library]", "pin =", "path =", "mode =", "entry =", "output ="] {
            assert!(!t.contains(absent), "{absent} should be omitted:\n{t}");
        }
        let mut m = Manifest::default();
        m.project.mode = Some(Mode::FlashTeX);
        m.project.flashtex_version = Some("1.0".into());
        m.fonts.sans = Some("Inter".into());
        let t = m.to_toml();
        assert!(t.contains("mode = \"flashtex\"") && t.contains("flashtex_version = \"1.0\""), "{t}");
        assert!(t.contains("[fonts]\nsans = \"Inter\"\n"), "{t}");
        assert_eq!(Manifest::parse(&t).unwrap().manifest, m);
    }

    #[test]
    fn with_packages_dedupes_and_replaces_placeholders() {
        // A duplicated key line collapses to one with the new value.
        let t = Manifest::with_packages("[packages]\nfetch = \"ask\"\nfetch = \"ask\"\n", Some(FetchPolicy::Never), None);
        assert_eq!(t, "[packages]\nfetch = \"never\"\n");
        // A commented-out key is replaced in place, not appended beside.
        let mut pins = BTreeMap::new();
        pins.insert("siunitx".to_string(), "3.3.24".to_string());
        let t = Manifest::with_packages("[packages]\n# fetch = \"ask\"\n# pin = {}\n", Some(FetchPolicy::Always), Some(&pins));
        let p = Manifest::parse(&t).unwrap();
        assert_eq!(p.manifest.packages.fetch, FetchPolicy::Always);
        assert_eq!(p.manifest.packages.pin, pins);
        assert_eq!(t.lines().filter(|l| l.contains("fetch =")).count(), 1);
        assert!(t.lines().any(|l| l.starts_with("fetch = \"always\"")), "{t}");
        // An empty file grows just the table.
        assert_eq!(Manifest::with_packages("", Some(FetchPolicy::Never), None), "[packages]\nfetch = \"never\"\n");
    }

    #[test]
    fn with_mode_ignores_lookalike_tables_and_keeps_crlf_comments() {
        // `[projectx]` is not `[project]`: a real table is appended.
        let w = check_with_mode("[projectx]\nmode = \"z\"\n", Mode::Unicode);
        assert_eq!(w, "[projectx]\nmode = \"z\"\n\n[project]\nmode = \"unicode\"\n");
        // Replacing in place keeps CRLF and the trailing comment.
        let w = check_with_mode("[project]\r\nmode = \"classic\" # chosen\r\n", Mode::Unicode);
        assert_eq!(w, "[project]\r\nmode = \"unicode\" # chosen\r\n");
        // A file of only comments grows a table after a blank line.
        assert_eq!(
            check_with_mode("# just a comment\n", Mode::Classic),
            "# just a comment\n\n[project]\nmode = \"classic\"\n"
        );
    }

    #[test]
    fn quoting_helpers_quote_only_when_needed() {
        assert_eq!(quote_key("siunitx"), "siunitx");
        assert_eq!(quote_key("a-b_c9"), "a-b_c9");
        assert_eq!(quote_key("odd name"), "\"odd name\"");
        assert_eq!(quote_key("a.b"), "\"a.b\"");
        assert_eq!(quote_key(""), "\"\"");
        assert_eq!(quote("plain"), "\"plain\"");
        assert_eq!(trailing_comment("k = \"a\\\"#b\" # real"), " # real");
        assert_eq!(trailing_comment("k = \"#\""), "");
        assert_eq!(trailing_comment("k = \"a\\\\\" # c"), " # c");
    }
}
