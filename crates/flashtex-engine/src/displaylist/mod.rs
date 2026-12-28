//! The display-list writer: `display-list-v3` (docs/protocol/display-list-v3.md)
//! at every `\shipout`, for the preview (DESIGN.md §6.1).
//!
//! How it observes the engine, without changing anything TeX computes:
//!
//! * **Geometry** is read from the page's PDF content stream as pdfTeX's own
//!   traversal writes it. `pdfshipoutbegin` and `pdfshipoutend` (the C
//!   calls that bracket the stream in `pdf_ship_out`) start and finish a
//!   capture; `write_pdf`/`write_zip` hand over the bytes of each buffer
//!   flush in between ([`tap`]). The stream is then read as a PDF viewer
//!   reads it ([`interp`]), in exact decimal arithmetic, so the glyph and
//!   rule positions are the PDF's.
//! * **Provenance** comes from the hooks of `changes/displaylist.ch`: every
//!   node allocated gets the source span (file and line) and column of the
//!   moment in a side table indexed like `mem` ([`Globals::dl_new_node`]),
//!   and the traversal marks the stream offset at which it outputs each node
//!   ([`Globals::dl_node`]), so each item takes the span of the node that
//!   drew it.
//! * **Links and destinations** are read from pdfTeX's own lists
//!   (`pdf_annot_list`'s link annotations, `pdf_link_list`, `pdf_dest_list`)
//!   at the end of the page, where their rectangles are final.
//!
//! **Where the pages go** ([`Sink`]): with `FLASHTEX_DISPLAY_LIST`
//! ([`init_from_env`]: `fd:N`, an inherited descriptor; `socket:PATH` or
//! `pipe:NAME`, a listening endpoint; or a file path) the
//! frames are written as the engine ships each page out, with the fonts,
//! images and sources each page needs before it. The engine host
//! (`crate::host::server`) installs its own sink ([`init_with_sink`]) and
//! serves the same frames to its clients ([`Peer`]). Nothing runs unless one
//! of them was set up; the hooks then cost one relaxed atomic load.
//!
//! **Checkpoints** (DESIGN.md §5.2): the side table is engine state that
//! lives outside the word space, like pdfTeX's C parts, so it travels in
//! their snapshot (`crate::pdftex::CState`, [`snapshot`]/[`restore`]) as
//! copy-on-write chunks. What the writer caches from engine state (font and
//! image keys by id, glyph widths, the file-name cache) is dropped at every
//! restore. File and span ids, and resources by key, are names: they
//! outlive restores and compiles, so a page kept from an earlier compile
//! still means what it meant ([`move_lines`] keeps spans on their lines
//! across an edit).

pub mod fixed;
pub mod interp;
mod pdfdict;
pub mod reads;

/// The bytes of shading `/<name>` of `resources` (the inside of a resources
/// dictionary) when the display list carries it (spec §4.8): axial or
/// radial, in a Device space, with functions it reads, nothing indirect.
/// The Unicode engine's writer asks the same for `sh` as this one does.
pub fn carried_shading(resources: &[u8], name: &[u8]) -> Option<Vec<u8>> {
    pdfdict::shading(resources, name)
}

/// The base's components of pattern space `/<name>` of `spaces` (a
/// `/ColorSpace` dictionary) when the display list carries it (spec §4.11);
/// 0 for `/Pattern` alone.
pub fn carried_pattern_space(spaces: &[u8], name: &[u8]) -> Option<u8> {
    pdfdict::pattern_space(spaces, name)
}

/// Whether the inside `attr` of a pattern stream's dictionary is a tiling
/// pattern the display list carries (spec §4.11).
pub fn carried_tiling_pattern(attr: &[u8]) -> bool {
    pdfdict::tiling_pattern(attr)
}

/// FILL_PATTERN's dictionary and content for shading pattern `dict` (`<< …
/// >>`, its `/Shading` a reference) of the mesh shading stream `attr` (the
/// inside of its dictionary, without `/Length`) and `data`, when the
/// display list carries it (spec §4.11, `shading-pattern`).
pub fn carried_shading_pattern(
    dict: &[u8],
    attr: &[u8],
    data: &[u8],
) -> Option<(Vec<u8>, Vec<u8>)> {
    let (m, _) = pdfdict::shading_pattern(dict)?;
    pdfdict::mesh_shading(attr).then(|| {
        let p = shading_pattern(m, attr, data);
        (p.dict, p.content)
    })
}

use crate::generated::Globals;
use crate::resolver::Format;
use crate::system::StatSig;
use fixed::{Fx, Mat};
use flashtex_display_list::frame::write_frame;
use flashtex_display_list::json::{s as js, Json};
use flashtex_display_list::kind;
use flashtex_display_list::page::{
    flags, Dest, Link, LinkBorder, LinkKind, Page, StreamKind, NO_COLUMN,
};
use flashtex_display_list::resource::{Font, Sources, SpanShifts};
use flashtex_display_list::sha256::{hex, sha256, Sha256};
use interp::Marker;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::sync::atomic::{
    AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering,
};
use std::sync::Arc;

static ENABLED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static DL: RefCell<Option<Box<State>>> = const { RefCell::new(None) };
    /// Where emitted pages go (apart from `DL`, so that a sink may call
    /// back into the writer: [`Peer::send`] reads resources).
    static SINK: RefCell<Option<Box<dyn Sink>>> = const { RefCell::new(None) };
    /// Nanoseconds this thread spent turning shipped streams into display
    /// lists (`dl_emit` before the sink), for the host's stage timings.
    static EMIT_NS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Nanoseconds this thread has spent building display lists (interpreting
/// the shipped content stream, encoding the page), not counting the sink.
pub fn emit_ns() -> u64 {
    EMIT_NS.with(|c| c.get())
}

/// Whether a display list is being written (in this process).
#[inline(always)]
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

// eqtb locations the writer reads: pdftex.web's `count_base` and
// `int_base+mag_code`, taken from the translation (web2rust emits WEB's
// macros as constants), so a regeneration moves them too.
// `tests::eqtb_locations_match_the_translation` checks that `pdf_ship_out`
// and `pdf_print_mag_bp` still read them.
const COUNT_BASE: usize = crate::generated::consts::count_base as usize;
const PAGE_ATTR_LOC: usize = crate::generated::consts::pdf_page_attr_loc as usize;
const PAGES_ATTR_LOC: usize = crate::generated::consts::pdf_pages_attr_loc as usize;
const PDF_PAGE_RESOURCES_LOC: usize = crate::generated::consts::pdf_page_resources_loc as usize;
const MAG_LOC: usize =
    (crate::generated::consts::int_base + crate::generated::consts::mag_code) as usize;

/// Packed source location: span (32 bits, 0 = none) and column (16,
/// [`NO_COLUMN`] = unknown).
type Loc = u64;

fn loc_pack(span: u32, col: u16) -> Loc {
    ((span as u64) << 16) | col as u64
}

fn loc_span(l: Loc) -> u32 {
    (l >> 16) as u32
}
fn loc_col(l: Loc) -> u16 {
    (l & 0xffff) as u16
}

struct Capture {
    form: bool,
    /// Page: its 0-based index. Form: the `/Fm` number.
    id: u32,
    bytes: Vec<u8>,
    /// Where in the PDF buffer the stream's unread bytes start.
    buf_start: i32,
    markers: Vec<Marker>,
    last_loc: Loc,
    draft: bool,
    /// A form that is a transparency group (`dl_xform_attr`).
    group: bool,
}

/// A font resource, by key.
struct FontRes {
    info: Json,
    program: Arc<Vec<u8>>,
    /// Its `format`.
    format: &'static str,
    /// Why its glyphs cannot be drawn from the display list, if they
    /// cannot (a Type 3 font without its bitmaps).
    problem: Option<String>,
}

/// The `format`s every reader of 3.1 knows; the others (`truetype`,
/// `opentype`, `type3`) carry a program only for a reader that lists them
/// in `COMPILE.font_formats` (docs/protocol/display-list-v3.md §5.1).
const BASE_FONT_FORMATS: &[&str] = &["type1", "none"];

/// A Type 3 font's advances: per code the numerator, and the denominator
/// (`None`: not a font the writer can place).
type Advances = Option<(Box<[i64; 256]>, i64)>;

/// How pdfTeX writes font `/F<n>` (writefont.c's `dopdffont`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FontKind {
    /// A map entry with a font file or a built-in font.
    Mapped,
    /// Type 3 from a PK file (no map entry, or a bitmap entry).
    Pk,
    /// Type 3 from a `.pgc` file.
    Pgc,
}

/// A font file's program, as last read.
struct Program {
    /// The file's signature, taken before it was read.
    sig: StatSig,
    data: Arc<Vec<u8>>,
    sha: [u8; 32],
}

/// A mapped font's key as `dl_font_key` made it, kept across restores and
/// compiles (`State::font_memo`): the key follows from the font's map
/// entry, its kind, and the font file the entry names as the lookup found
/// it and the file then held.
struct FontMemo {
    key: [u8; 32],
    /// The font file's lookup (name, format), what it found, and that
    /// file's signature taken before its program was read.
    file: Option<(String, Format, Option<String>, Option<StatSig>)>,
    /// The SHA-256 of the program read from that file (`compile_scope`
    /// tells a changed program from a signature that only moved).
    sha: [u8; 32],
    /// The encoding file the entry names, as `read_enc` found it.
    enc: Option<(String, KeyFile)>,
    /// The compile the key holds in (`State::compile`).
    compile: u64,
}

/// A file a font's key was made from beside its program (lane
/// INCR-AUDIT-3): what its lookup found, and the SHA-256 of what that file
/// held (of nothing, where it found none or could not read it). No journal
/// lists these files (an encoding, a PK font: pdfTeX reads them only as
/// the PDF ends), so `compile_scope` looks them up again.
#[derive(Clone, PartialEq)]
struct KeyFile {
    found: Option<String>,
    sha: [u8; 32],
}

impl KeyFile {
    /// `found`, with the SHA-256 of what it holds now.
    fn of(found: Option<String>) -> KeyFile {
        let sha = found
            .as_deref()
            .and_then(read_program)
            .map_or_else(|| sha256(&[]), |(_, sha, _)| sha);
        KeyFile { found, sha }
    }
}

/// `State::fonts_asked`: the files and directories (`fswatch::Asked`), and
/// what else the answers rest on.
#[derive(PartialEq)]
struct FontsFor {
    /// `State::fonts_made`.
    made: u64,
    /// The resolver's (`lookupproof::generation`).
    resolver: u64,
    output_directory: Option<String>,
}
type FontsAsked = (crate::fswatch::Asked, FontsFor);

/// A file's text, and the line of each of its spans there.
type LinesBefore = (Arc<Vec<u8>>, Vec<(u32, u32)>);

/// An encoding's glyph names, by code.
type GlyphNames = Arc<Vec<Vec<u8>>>;

struct State {
    // Names: they outlive restores and compiles.
    files: Vec<Vec<u8>>,
    file_paths: Vec<String>,
    file_ids: HashMap<Vec<u8>, u32>,
    /// Span id - 1 -> (file, line).
    spans: Vec<(u32, u32)>,
    /// (file, line) -> the span of that line: the lowest live span there.
    span_ids: SpanIndex,
    /// Spans of lines an edit replaced (`move_lines`): kept, never reused.
    /// A bit per span id.
    retired: Vec<u64>,
    /// Every `move_lines` as a shift `(file, old_end, new_end - old_end)`:
    /// the spans of the file from `old_end` on moved by that many lines.
    /// `span_shifts[0]` is shift number `span_shift_base`; a reader that
    /// accepts `span-shift-v1` is sent those after the last it was sent
    /// (`Peer::moved`), not every moved span.
    span_shifts: Vec<(u32, u32, i64)>,
    span_shift_base: u64,
    /// [`read_as`].
    read_as: Option<ReadAs>,
    // Resources by key: descriptions that do not depend on engine state.
    fonts: HashMap<[u8; 32], FontRes>,
    images: HashMap<[u8; 32], Json>,
    programs: HashMap<String, Program>,
    /// Encoding files' glyph names, by the file's SHA-256.
    encodings: HashMap<[u8; 32], Option<GlyphNames>>,
    /// Type 1 programs' built-in encodings, by the program's SHA-256.
    builtin_encodings: HashMap<[u8; 32], Arc<Vec<Vec<u8>>>>,
    // Engine state as the writer saw it: dropped at every restore.
    font_keys: HashMap<u32, [u8; 32]>,
    image_keys: HashMap<u32, [u8; 32]>,
    /// What an included PDF page reads where it is drawn (`dl_image_reads`),
    /// by image key: the file's identity and the page.
    image_reads: HashMap<[u8; 32], u32>,
    widths: HashMap<u32, Option<Box<[i64; 256]>>>,
    /// Type 3 (PK) fonts' advances: numerators and their denominator.
    advances: HashMap<u32, Advances>,
    font_kinds: HashMap<u32, FontKind>,
    /// Mapped fonts' keys by their map entry (`font_ident`): they outlive
    /// restores, and hold in a compile only where `compile_scope` vouched
    /// for what they were made from, or the compile made them.
    font_memo: HashMap<Vec<u8>, FontMemo>,
    /// The PK file each Type 3 font's key was made from, by font name and
    /// resolution (lane INCR-AUDIT-3): `compile_scope` looks them up again.
    type3_files: HashMap<(Vec<u8>, u32), KeyFile>,
    /// The encoding files Type 3 fonts' keys were made from, by name.
    type3_encs: HashMap<String, KeyFile>,
    /// Counts the new entries made in the three maps above.
    fonts_made: u64,
    /// What the last `vouch_for_fonts` that found every one of them as it
    /// was had asked.
    fonts_asked: Option<FontsAsked>,
    /// The compile now (`compile_scope`): every compile, its end, and every
    /// new job counts one.
    compile: u64,
    capture: Option<Capture>,
    cwd: Option<std::path::PathBuf>,
    /// The text each user file's spans are numbered in (`set_span_text`,
    /// `catch_up`), by the path `file_paths` names it by.
    span_texts: HashMap<String, std::sync::Arc<Vec<u8>>>,
    /// By file id: the text of a file at the last compile that ran to its
    /// end, and the line of each of its spans there, once an edit has moved
    /// them (`follow_text`).
    lines_before: HashMap<u32, LinesBefore>,
    /// The last page or form emitted at each index, with what it was made
    /// from (`Memo`): a stream shipped again from the same inputs -- a
    /// document's next `.aux` pass, the unchanged pages a restart re-runs --
    /// is the same display list, which is then not built again. Names, like
    /// the spans: it outlives restores (each entry checks itself).
    memo: HashMap<(bool, u32), Memo>,
    /// The forms a persisted S₀ brought (`keep_forms`), to be emitted before
    /// this process's first page or form (`Globals::dl_send_kept_forms`):
    /// its run starts after the preamble that wrote them.
    kept_pending: Vec<KeptForm>,
    /// What those forms read (`KeptForm::reads`), by `/Fm` number, for a
    /// form `memo` does not have (`WidthEnv::written_form_reads`).
    kept_reads: HashMap<u32, (u32, Deferred)>,
    /// Those forms, and the ones a loaded S₁ brought
    /// (`Globals::dl_keep_s1_forms`), by `/Fm` number: this process never
    /// builds them, and an S₁ it stores holds them too ([`emitted_forms`]).
    kept_forms: HashMap<u32, KeptForm>,
    /// The raw objects pdfTeX has written (`\pdfobj`, `dl_obj`), by
    /// number: the last bytes each was written with, in this run or an
    /// earlier one. Names: they outlive restores (each use says which).
    objs: HashMap<u32, Arc<Vec<u8>>>,
    /// The `\pdfobj stream`s pdfTeX wrote: the attributes (the inside of
    /// the stream's dictionary) and the data, by object (pgf's patterns).
    streams: HashMap<u32, ObjStream>,
    /// The streams emitted with a resource read from an object (an
    /// ExtGState, pgf's `/ColorSpace` or `/Pattern` dictionary), to be
    /// built again when pdfTeX writes it (`dl_obj`) where they read it
    /// before it was written in this run or from other bytes; and those
    /// drawing a form pdfTeX had not written yet (`Job::forms`), to be built
    /// again when it is (`dl_forms_written`). The first are kept across
    /// restores: a page the restored checkpoint keeps is not shipped again,
    /// and must follow the object pgf (or a `\pdfobj`) writes at the end of
    /// the document all the same.
    waiting: Vec<Job>,
    /// The object `dl_obj` is writing (pdfTeX marks it written after).
    writing: Option<u32>,
    /// The `/Fm` number of the form whose stream begins next, when its
    /// `\pdfxform attr` makes it a transparency group (`dl_xform_attr`).
    group_form: Option<u32>,
}

/// What `dl_emit` builds a display list from, kept for a stream that
/// waits for an object (`State::waiting`).
struct Job {
    form: bool,
    id: u32,
    draft: bool,
    bytes: Vec<u8>,
    markers: Vec<Marker>,
    kind: StreamKind,
    bh: Fx,
    ctm: Mat,
    prefix: Vec<u8>,
    /// The counts, links and destinations, and the box.
    frame: Page,
    wsp: i32,
    hsp: i32,
    digest: [u64; 4],
    /// It waits for a form pdfTeX has not written (`dl_wait`): only such a
    /// job is built again when pdfTeX writes a form (`dl_forms_written`);
    /// one that waits for an ExtGState alone waits for its object.
    forms: bool,
    /// A page without a `/Rotate` of its own (`Memo::rotate_inherited`).
    rotate_inherited: bool,
}

/// [`read_as`]: the lines of `path` (absolute) from `from` on are `delta`
/// further along in the file.
struct ReadAs {
    path: String,
    from: u32,
    delta: i32,
}

impl ReadAs {
    fn line(&self, path: &str, line: u32) -> u32 {
        if path == self.path && line >= self.from {
            line.saturating_add_signed(self.delta)
        } else {
            line
        }
    }
}

impl State {
    fn new() -> State {
        State {
            files: Vec::new(),
            file_paths: Vec::new(),
            file_ids: HashMap::new(),
            spans: Vec::new(),
            span_ids: SpanIndex::default(),
            retired: Vec::new(),
            span_shifts: Vec::new(),
            span_shift_base: 0,
            read_as: None,
            fonts: HashMap::new(),
            images: HashMap::new(),
            programs: HashMap::new(),
            encodings: HashMap::new(),
            type3_files: HashMap::new(),
            type3_encs: HashMap::new(),
            fonts_made: 0,
            fonts_asked: None,
            builtin_encodings: HashMap::new(),
            font_keys: HashMap::new(),
            image_keys: HashMap::new(),
            image_reads: HashMap::new(),
            widths: HashMap::new(),
            advances: HashMap::new(),
            font_kinds: HashMap::new(),
            font_memo: HashMap::new(),
            compile: 0,
            capture: None,
            cwd: std::env::current_dir().ok(),
            span_texts: HashMap::new(),
            lines_before: HashMap::new(),
            memo: HashMap::new(),
            kept_pending: Vec::new(),
            kept_reads: HashMap::new(),
            kept_forms: HashMap::new(),
            objs: HashMap::new(),
            streams: HashMap::new(),
            waiting: Vec::new(),
            writing: None,
            group_form: None,
        }
    }

    fn file_id(&mut self, name: &[u8]) -> u32 {
        if let Some(&i) = self.file_ids.get(name) {
            return i;
        }
        if self.files.len() >= 0x7ffe {
            return 0;
        }
        self.files.push(name.to_vec());
        let id = self.files.len() as u32;
        self.file_ids.insert(name.to_vec(), id);
        let path = self.absolute(&String::from_utf8_lossy(name));
        self.file_paths.push(path);
        id
    }

    /// The absolute path of the file TeX or the journal names `name`.
    fn absolute(&self, name: &str) -> String {
        match &self.cwd {
            Some(cwd) if !name.starts_with('/') => {
                let p = cwd.join(name.trim_start_matches("./"));
                p.to_string_lossy().into_owned()
            }
            _ => name.to_string(),
        }
    }

    /// [`line_now`] of file `f`.
    fn line_now(&self, f: u32, line: u32) -> u32 {
        let path = (f as usize)
            .checked_sub(1)
            .and_then(|i| self.file_paths.get(i));
        match (&self.read_as, path) {
            (Some(r), Some(p)) => r.line(p, line),
            _ => line,
        }
    }

    fn span_id(&mut self, file: u32, line: u32) -> u32 {
        if file == 0 {
            return 0;
        }
        if let Some(s) = self.span_ids.get(file, line) {
            return s;
        }
        self.spans.push((file, line));
        let id = self.spans.len() as u32;
        self.span_ids.insert_new(file, line, id);
        id
    }

    fn is_retired(&self, id: u32) -> bool {
        self.retired
            .get(id as usize / 64)
            .is_some_and(|w| w >> (id % 64) & 1 == 1)
    }

    fn retire(&mut self, id: u32) {
        let i = id as usize / 64;
        if self.retired.len() <= i {
            self.retired.resize(i + 1, 0);
        }
        self.retired[i] |= 1 << (id % 64);
    }
}

/// `State::span_ids`: for each file, a table by line (lines below
/// [`SpanIndex::DENSE`]), and a map for the lines past it. `move_lines`
/// re-keys every span after an edit, which a hashed (file, line) map made
/// a hash removal and insertion per span: 0.7 ms a keystroke in the middle
/// of a 1,000-page document (lane P4-PAGE-COST).
#[derive(Default)]
struct SpanIndex {
    /// File id - 1 -> line -> span id (0: none).
    dense: Vec<Vec<u32>>,
    far: HashMap<(u32, u32), u32>,
}

impl SpanIndex {
    const DENSE: u32 = 1 << 20;

    fn get(&self, file: u32, line: u32) -> Option<u32> {
        if line >= Self::DENSE {
            return self.far.get(&(file, line)).copied();
        }
        let id = *self.dense.get(file as usize - 1)?.get(line as usize)?;
        (id != 0).then_some(id)
    }

    /// Key (file, line) to `id` unless it has a span already.
    fn insert_new(&mut self, file: u32, line: u32, id: u32) {
        if line >= Self::DENSE {
            self.far.entry((file, line)).or_insert(id);
            return;
        }
        let f = file as usize - 1;
        if self.dense.len() <= f {
            self.dense.resize_with(f + 1, Vec::new);
        }
        let t = &mut self.dense[f];
        if t.len() <= line as usize {
            t.resize(line as usize + 1, 0);
        }
        if t[line as usize] == 0 {
            t[line as usize] = id;
        }
    }

    /// Drop every key of `file` on a line from `from` on.
    fn clear_from(&mut self, file: u32, from: u32) {
        if let Some(t) = self.dense.get_mut(file as usize - 1) {
            t.truncate(from as usize);
        }
        if !self.far.is_empty() {
            self.far.retain(|&(f, l), _| f != file || l < from);
        }
    }

    #[cfg(test)]
    fn to_map(&self) -> HashMap<(u32, u32), u32> {
        let mut m = self.far.clone();
        for (f, t) in self.dense.iter().enumerate() {
            for (l, &id) in t.iter().enumerate() {
                if id != 0 {
                    m.insert((f as u32 + 1, l as u32), id);
                }
            }
        }
        m
    }
}

// ---------------------------------------------------------------------------
// set-up, sinks and peers

/// A page's or form's encoded body (`PAGE`/`FORM`), shared by the writer's
/// memo (`State::memo`) and the host's page cache, which hold the same one.
/// It may be gzip-packed in place (`set_packed`, the host's packer: lane
/// MEMORY), which both holders then see; it always reads back as the bytes
/// it was made with (`bytes`).
pub struct Body {
    len: usize,
    state: std::sync::Mutex<BodyState>,
}

enum BodyState {
    Plain(Arc<Vec<u8>>),
    /// The gzip of the bytes, and their SHA-256 (to compare without
    /// unpacking).
    Packed {
        z: Vec<u8>,
        sha: [u8; 32],
    },
}

impl std::fmt::Debug for Body {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Body({} bytes{})",
            self.len,
            if self.is_packed() { ", packed" } else { "" }
        )
    }
}

impl Body {
    pub fn new(bytes: Vec<u8>) -> Body {
        Body {
            len: bytes.len(),
            state: std::sync::Mutex::new(BodyState::Plain(Arc::new(bytes))),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, BodyState> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Bytes unpacked.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn is_packed(&self) -> bool {
        matches!(*self.state(), BodyState::Packed { .. })
    }

    /// The bytes as made (unpacked, into a copy of their own, if packed).
    pub fn bytes(&self) -> Arc<Vec<u8>> {
        match &*self.state() {
            BodyState::Plain(b) => b.clone(),
            BodyState::Packed { z, .. } => Arc::new(unpack(z, self.len)),
        }
    }

    /// The bytes while they are not packed (what a packer packs).
    pub fn plain(&self) -> Option<Arc<Vec<u8>>> {
        match &*self.state() {
            BodyState::Plain(b) => Some(b.clone()),
            BodyState::Packed { .. } => None,
        }
    }

    /// Hold `z`, the gzip of the bytes, and `sha`, their SHA-256, instead
    /// of the bytes (unless packed already).
    pub fn set_packed(&self, mut z: Vec<u8>, sha: [u8; 32]) {
        // (kept until the page changes: no slack)
        z.shrink_to_fit();
        // (the bytes are freed once the lock is let go: a keystroke may want it)
        let _plain;
        let mut s = self.state();
        if matches!(*s, BodyState::Plain(_)) {
            _plain = std::mem::replace(&mut *s, BodyState::Packed { z, sha });
        }
    }

    /// Whether `other` holds the same bytes (packed: by SHA-256).
    pub fn same(&self, other: &Body) -> bool {
        if std::ptr::eq(self, other) {
            return true;
        }
        if self.len != other.len {
            return false;
        }
        let (a, b) = (self.digest_or_plain(), other.digest_or_plain());
        match (a, b) {
            (Err(x), Err(y)) => x == y,
            (Ok(x), Ok(y)) => x == y,
            (Ok(x), Err(y)) | (Err(y), Ok(x)) => x == body_digest(y.as_slice()),
        }
    }

    /// The SHA-256 if packed, else the bytes.
    fn digest_or_plain(&self) -> Result<[u8; 32], Arc<Vec<u8>>> {
        match &*self.state() {
            BodyState::Plain(b) => Err(b.clone()),
            BodyState::Packed { sha, .. } => Ok(*sha),
        }
    }

    /// Heap bytes it holds.
    pub fn heap_bytes(&self) -> usize {
        match &*self.state() {
            BodyState::Plain(b) => b.capacity(),
            BodyState::Packed { z, .. } => z.capacity(),
        }
    }
}

/// The SHA-256 of a body's bytes (`Body::set_packed`'s `sha`): the
/// distribution's accelerated one where it is built in, else the display
/// list's own (the same digest).
pub fn body_digest(b: &[u8]) -> [u8; 32] {
    #[cfg(feature = "distribution")]
    {
        use sha2::Digest;
        sha2::Sha256::digest(b).into()
    }
    #[cfg(not(feature = "distribution"))]
    {
        sha256(b)
    }
}

fn unpack(z: &[u8], len: usize) -> Vec<u8> {
    #[cfg(feature = "distribution")]
    {
        crate::bundle::gz::gunzip(z, len).expect("a body the host packed itself unpacks")
    }
    #[cfg(not(feature = "distribution"))]
    {
        let _ = (z, len);
        unreachable!("bodies are packed only with the distribution feature")
    }
}

/// One page or form the writer produced: the encoded `PAGE`/`FORM` body and
/// what a reader needs before it.
#[derive(Clone, Debug)]
pub struct Emitted {
    pub form: bool,
    /// Page: its 0-based index in the document (pdfTeX's `total_pages` at
    /// ship-out, which a checkpoint restores). Form: its `/Fm` number.
    pub index: u32,
    pub body: Arc<Body>,
    /// The content hash the body carries (spec §4.6).
    pub hash: [u8; 32],
    /// Font and image ids the items use, with their keys, in order of
    /// first use; forms the items draw; spans the items and links name.
    pub fonts: Vec<(u32, [u8; 32])>,
    pub images: Vec<(u32, [u8; 32])>,
    pub forms: Vec<u32>,
    pub spans: Vec<u32>,
}

/// Where the writer's pages go. Called on the engine's thread, while the
/// engine is inside `pdf_ship_out`: a sink must not run the engine.
pub trait Sink {
    fn emit(&mut self, e: Emitted);
    fn flush(&mut self) {}
}

/// Start the writer (before the engine allocates its first node) with
/// `sink`. Names and resources start empty; the working directory is the
/// one relative file names are taken from.
pub fn init_with_sink(sink: Box<dyn Sink>) {
    init(Some(sink));
}

/// The writer without a reader: for where things were typed.
pub fn init_for_places() {
    init(None);
}

fn init(sink: Option<Box<dyn Sink>>) {
    DL.with(|d| *d.borrow_mut() = Some(Box::new(State::new())));
    FORMS_AT.with(|a| a.borrow_mut().clear());
    SINK.with(|s| *s.borrow_mut() = sink);
    forget_engine_state();
    ENABLED.store(true, Ordering::Relaxed);
}

/// Replace the sink, keeping names and resources.
pub fn set_sink(sink: Box<dyn Sink>) {
    SINK.with(|s| *s.borrow_mut() = Some(sink));
}

/// Stop writing (the sink is dropped; names and resources too).
pub fn shut_down() {
    ENABLED.store(false, Ordering::Relaxed);
    SINK.with(|s| *s.borrow_mut() = None);
    DL.with(|d| *d.borrow_mut() = None);
}

/// Start writing display lists if `FLASHTEX_DISPLAY_LIST` asks for it
/// (before the engine allocates its first node). `FLASHTEX_DISPLAY_LIST_HAVE_FONTS`
/// lists font keys (hex, comma-separated) whose programs the reader holds.
pub fn init_from_env() {
    // The grammar (`fd:N`, `socket:PATH`, `pipe:NAME` or a file) lives in
    // one place, the protocol crate (spec §6.6).
    use flashtex_display_list::endpoint::{Endpoint, ENV};
    let ep = match Endpoint::from_env() {
        None => return,
        Some(Ok(ep)) => ep,
        Some(Err(e)) => {
            eprintln!("{e}");
            return;
        }
    };
    let w: Box<dyn Write> = match ep.open_writer() {
        Ok(w) => w,
        Err(e) => {
            eprintln!("{ENV}: {ep}: {e}");
            return;
        }
    };
    let peer = Peer {
        have_fonts: parse_font_keys(
            &std::env::var("FLASHTEX_DISPLAY_LIST_HAVE_FONTS").unwrap_or_default(),
        ),
        font_formats: std::env::var("FLASHTEX_DISPLAY_LIST_FONT_FORMATS")
            .ok()
            .map(|s| parse_font_formats(&s)),
        // A file's reader is our own: it takes `form-state`, unless
        // FLASHTEX_DISPLAY_LIST_ACCEPT is set and does not list it (the
        // socket host's export of a client that does not take it).
        form_state: std::env::var("FLASHTEX_DISPLAY_LIST_ACCEPT").map_or(true, |s| {
            parse_font_formats(&s).contains(flashtex_display_list::accept::FORM_STATE)
        }),
        // (the same for `image-state`)
        image_state: std::env::var("FLASHTEX_DISPLAY_LIST_ACCEPT").map_or(true, |s| {
            parse_font_formats(&s).contains(flashtex_display_list::accept::IMAGE_STATE)
        }),
        // A file's reader is our own: it takes SHADING, unless
        // FLASHTEX_DISPLAY_LIST_ACCEPT is set and does not list it (the
        // socket host's export for a client that does not take it).
        shading: std::env::var("FLASHTEX_DISPLAY_LIST_ACCEPT").map_or(true, |s| {
            parse_font_formats(&s).contains(flashtex_display_list::accept::SHADING)
        }),
        // (and FILL_ALPHA/STROKE_ALPHA, as SHADING)
        alpha: std::env::var("FLASHTEX_DISPLAY_LIST_ACCEPT").map_or(true, |s| {
            let a = parse_font_formats(&s);
            a.contains(flashtex_display_list::accept::ALPHA)
                || a.contains(flashtex_display_list::accept::COLOR_SPACES)
        }),
        soft_mask: std::env::var("FLASHTEX_DISPLAY_LIST_ACCEPT").map_or(true, |s| {
            parse_font_formats(&s).contains(flashtex_display_list::accept::SOFT_MASK)
        }),
        pattern: std::env::var("FLASHTEX_DISPLAY_LIST_ACCEPT").map_or(true, |s| {
            parse_font_formats(&s).contains(flashtex_display_list::accept::PATTERN)
        }),
        line_state: std::env::var("FLASHTEX_DISPLAY_LIST_ACCEPT").map_or(true, |s| {
            parse_font_formats(&s).contains(flashtex_display_list::accept::LINE_STATE)
        }),
        shading_pattern: std::env::var("FLASHTEX_DISPLAY_LIST_ACCEPT").map_or(true, |s| {
            parse_font_formats(&s).contains(flashtex_display_list::accept::SHADING_PATTERN)
        }),
        ..Peer::default()
    };
    init_with_sink(Box::new(StreamSink { w: Some(w), peer }));
}

/// `COMPILE.font_formats` (or `FLASHTEX_DISPLAY_LIST_FONT_FORMATS`): font
/// formats, separated by commas.
pub fn parse_font_formats(s: &str) -> HashSet<String> {
    s.split(',')
        .map(|f| f.trim().to_string())
        .filter(|f| !f.is_empty())
        .collect()
}

/// Font keys in hex, separated by commas (anything else is skipped).
pub fn parse_font_keys(s: &str) -> HashSet<[u8; 32]> {
    s.split(',').filter_map(|h| parse_key(h.trim())).collect()
}

/// A 64-digit hex key.
pub fn parse_key(h: &str) -> Option<[u8; 32]> {
    if h.len() != 64 {
        return None;
    }
    let mut k = [0u8; 32];
    for (i, b) in k.iter_mut().enumerate() {
        *b = u8::from_str_radix(h.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(k)
}

/// Flush the sink (the end of the run).
pub fn finish() {
    if !enabled() {
        return;
    }
    with_sink(|s| s.flush());
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    DL.with(|d| d.borrow_mut().as_mut().map(|st| f(st)))
}

/// Run `f` with the sink taken out, so that it may call back into the
/// writer.
fn with_sink(f: impl FnOnce(&mut dyn Sink)) {
    let Some(mut s) = SINK.with(|s| s.borrow_mut().take()) else {
        return;
    };
    f(&mut *s);
    SINK.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            *slot = Some(s);
        }
    });
}

/// The standalone engine's sink: frames to a file or descriptor, as the
/// pages are shipped.
struct StreamSink {
    w: Option<Box<dyn Write>>,
    peer: Peer,
}

impl Sink for StreamSink {
    fn emit(&mut self, e: Emitted) {
        let Some(w) = self.w.as_mut() else { return };
        let ok = self
            .peer
            .send(&e, &mut |k, b| write_frame(&mut *w, k, b).is_ok())
            && w.flush().is_ok();
        if !ok {
            // The reader went away: stop writing, keep typesetting.
            self.w = None;
        }
    }
    fn flush(&mut self) {
        if let Some(w) = self.w.as_mut() {
            if w.flush().is_err() {
                self.w = None;
            }
        }
    }
}

/// What one reader has been sent: which resource each id stands for, and
/// where each span it knows is. [`Peer::send`] sends a page with exactly
/// what the reader lacks before it: a `FONT` for an id it has not seen (or
/// that stood for another font), an `IMAGE` likewise, a `SOURCES` for new
/// files and spans (or spans that moved).
/// The shifts `State::span_shifts` keeps for readers behind.
const SPAN_SHIFT_LOG: usize = 4096;

#[derive(Default)]
pub struct Peer {
    /// Font keys whose programs the reader holds (`have_fonts`).
    pub have_fonts: HashSet<[u8; 32]>,
    /// The font formats beyond [`BASE_FONT_FORMATS`] whose programs the
    /// reader takes (`COMPILE.font_formats`); `None`: all (a file or
    /// descriptor sink, whose reader is our own).
    pub font_formats: Option<HashSet<String>>,
    /// The reader accepts `form-state` (spec §4.3): a FORM flagged INHERITS
    /// starts from the state where it is drawn. Without it, a stream flagged
    /// FORM_STATE is sent INCOMPLETE.
    pub form_state: bool,
    /// The reader accepts `image-state` (spec §5.2): an included PDF page
    /// starts from the state where it is drawn. Without it, a stream flagged
    /// IMAGE_STATE is sent INCOMPLETE, without its LINE_STATE items.
    pub image_state: bool,
    fonts: HashMap<u32, [u8; 32]>,
    images: HashMap<u32, [u8; 32]>,
    spans: HashMap<u32, (u32, u32)>,
    files: HashSet<u32>,
    /// The reader accepts `span-shift-v1` (spec §5.3.1): [`Peer::moved`]
    /// sends it the shifts since the last, and re-declares only the spans
    /// they do not place.
    pub span_shift: bool,
    /// The reader accepts `shading` (spec §4.8); without it, a stream with
    /// SHADING items is sent with them UNSUPPORTED, INCOMPLETE.
    pub shading: bool,
    /// The reader accepts `alpha` or `color-spaces` (spec §11.3); without
    /// either, a stream with FILL_ALPHA or STROKE_ALPHA items is sent with
    /// them UNSUPPORTED (`gs`), INCOMPLETE.
    pub alpha: bool,
    /// The reader accepts `soft-mask` (spec §4.10); without it, SOFT_MASK
    /// items are sent UNSUPPORTED (`gs /SMask`), INCOMPLETE.
    pub soft_mask: bool,
    /// The reader accepts `pattern` (spec §4.11); without it, FILL_PATTERN
    /// items are sent UNSUPPORTED (`fill colour space`), INCOMPLETE.
    pub pattern: bool,
    /// The reader accepts `line-state` (spec §11.4); without it, LINE_STATE
    /// items are sent UNSUPPORTED, INCOMPLETE.
    pub line_state: bool,
    /// The reader accepts `shading-pattern` (spec §4.11); without it, a
    /// FILL_PATTERN of a shading pattern is sent UNSUPPORTED, INCOMPLETE.
    pub shading_pattern: bool,
    /// The number of `State::span_shifts` this reader's spans account for.
    shift_seq: u64,
}

impl Peer {
    /// Forget what was sent (the reader starts afresh).
    pub fn reset(&mut self) {
        self.fonts.clear();
        self.images.clear();
        self.spans.clear();
        self.files.clear();
        self.shift_seq = with(|st| st.span_shift_base + st.span_shifts.len() as u64).unwrap_or(0);
    }

    /// Send `e`, preceded by the resources and sources the reader lacks.
    /// `send` returns `false` once the reader is gone; so does this.
    pub fn send(&mut self, e: &Emitted, send: &mut dyn FnMut(u8, &[u8]) -> bool) -> bool {
        for &(id, key) in &e.fonts {
            if self.fonts.get(&id) == Some(&key) {
                continue;
            }
            // A program in a format the reader did not ask for is sent as
            // if held: the reader sees the format and draws the page from
            // the PDF.
            let withheld = self.font_formats.as_ref().is_some_and(|ok| {
                with(|st| st.fonts.get(&key).map(|f| f.format))
                    .flatten()
                    .is_some_and(|f| !BASE_FONT_FORMATS.contains(&f) && !ok.contains(f))
            });
            let held = self.have_fonts.contains(&key) || withheld;
            if let Some(body) = font_body(id, &key, held) {
                if !send(kind::FONT, &body) {
                    return false;
                }
            }
            self.fonts.insert(id, key);
        }
        for &(id, key) in &e.images {
            if self.images.get(&id) == Some(&key) {
                continue;
            }
            if let Some(body) = image_body(id, &key) {
                if !send(kind::IMAGE, &body) {
                    return false;
                }
            }
            self.images.insert(id, key);
        }
        if let Some(src) = self.sources_for(&e.spans) {
            if !send(kind::SOURCES, &src) {
                return false;
            }
        }
        let (k, sk) = if e.form {
            (kind::FORM, StreamKind::Form)
        } else {
            (kind::PAGE, StreamKind::Page)
        };
        // (the bytes as made, unpacked if the host packed them; then each
        // capability the reader lacks adapts the body in turn: what it does
        // not accept is UNSUPPORTED in what it gets)
        use flashtex_display_list::page::{
            without_alpha, without_form_state, without_image_state, without_line_state,
            without_patterns, without_shading_patterns, without_shadings, without_soft_masks,
        };
        type Strip = fn(StreamKind, &[u8]) -> Option<Vec<u8>>;
        let plain = e.body.bytes();
        let mut body: Option<Vec<u8>> = None;
        for (ok, strip) in [
            (self.shading, without_shadings as Strip),
            (self.alpha, without_alpha),
            (self.soft_mask, without_soft_masks),
            (self.pattern, without_patterns),
            (self.image_state, without_image_state),
            (self.line_state, without_line_state),
            (self.shading_pattern, without_shading_patterns),
            (self.form_state, |_, b| without_form_state(b)),
        ] {
            if !ok {
                if let Some(b) = strip(sk, body.as_deref().unwrap_or(&plain)) {
                    body = Some(b);
                }
            }
        }
        send(k, body.as_deref().unwrap_or(&plain))
    }

    /// A `SOURCES` body for the spans (and their files) the reader does not
    /// have where they are now.
    pub fn sources_for(&mut self, spans: &[u32]) -> Option<Vec<u8>> {
        let mut src = Sources::default();
        with(|st| {
            for &s in spans {
                let Some(&(file, line)) = st.spans.get(s as usize - 1) else {
                    continue;
                };
                if self.spans.get(&s) == Some(&(file, line)) {
                    continue;
                }
                if self.files.insert(file) {
                    if let Some(p) = st.file_paths.get(file as usize - 1) {
                        src.files.push((file, p.clone()));
                    }
                }
                src.spans.push((s, file, line));
                self.spans.insert(s, (file, line));
            }
        });
        (!src.files.is_empty() || !src.spans.is_empty()).then(|| src.to_json_string().into_bytes())
    }

    /// The frames that tell the reader where the spans it knows went since
    /// the last time ([`move_lines`]): for a reader that accepts
    /// `span-shift-v1`, a `SPAN_SHIFT` with the shifts since then and a
    /// `SOURCES` re-declaring only the spans the shifts do not place (a
    /// span that moved some other way, or was sent where it already was);
    /// else [`Peer::moved_spans`]. Applying them gives the reader exactly
    /// the spans a `SOURCES` of every moved span would.
    pub fn moved(&mut self) -> Vec<(u8, Vec<u8>)> {
        if !self.span_shift {
            return self
                .moved_spans()
                .map(|b| vec![(kind::SOURCES, b)])
                .unwrap_or_default();
        }
        let mut out = Vec::new();
        with(|st| {
            let end = st.span_shift_base + st.span_shifts.len() as u64;
            // The reader's shifts, on files it holds spans of; none when
            // it is too far behind (then every moved span is re-declared).
            let shifts = SpanShifts {
                shifts: if self.shift_seq >= st.span_shift_base {
                    st.span_shifts[(self.shift_seq - st.span_shift_base) as usize..]
                        .iter()
                        .copied()
                        .filter(|(f, _, _)| self.files.contains(f))
                        .collect()
                } else {
                    Vec::new()
                },
            };
            self.shift_seq = end;
            let mut src = Sources::default();
            for (s, at) in self.spans.iter_mut() {
                let Some(&now) = st.spans.get(*s as usize - 1) else {
                    *at = shifts.apply(*at); // (as the reader will have it)
                    continue;
                };
                if shifts.apply(*at) != now {
                    src.spans.push((*s, now.0, now.1));
                }
                *at = now;
            }
            src.spans.sort_unstable_by_key(|x| x.0);
            for &(_, file, _) in &src.spans {
                if self.files.insert(file) {
                    if let Some(p) = st.file_paths.get(file as usize - 1) {
                        src.files.push((file, p.clone()));
                    }
                }
            }
            if !shifts.shifts.is_empty() {
                out.push((kind::SPAN_SHIFT, shifts.to_json().to_string().into_bytes()));
            }
            if !src.files.is_empty() || !src.spans.is_empty() {
                out.push((kind::SOURCES, src.to_json_string().into_bytes()));
            }
        });
        out
    }

    /// A `SOURCES` body re-declaring the spans the reader knows that have
    /// moved since ([`move_lines`]), if any.
    pub fn moved_spans(&mut self) -> Option<Vec<u8>> {
        // (`sources_for` of the moved spans, sorted, in one pass over the
        // reader's spans: a split near the middle of a 1,000-page source
        // moves every later span; lane T7-HEADROOM)
        let mut src = Sources::default();
        with(|st| {
            for (s, at) in self.spans.iter_mut() {
                if let Some(&now) = st.spans.get(*s as usize - 1) {
                    if now != *at {
                        *at = now;
                        src.spans.push((*s, now.0, now.1));
                    }
                }
            }
            src.spans.sort_unstable_by_key(|x| x.0);
            for &(_, file, _) in &src.spans {
                if self.files.insert(file) {
                    if let Some(p) = st.file_paths.get(file as usize - 1) {
                        src.files.push((file, p.clone()));
                    }
                }
            }
        });
        (!src.files.is_empty() || !src.spans.is_empty()).then(|| src.to_json_string().into_bytes())
    }
}

/// Lane REOPEN-2: the writer's names (its files and their spans) as a
/// reopen takes them back ([`names`], [`restore_names`]): the pages a host
/// kept across a reopen name spans by these ids, which the new process's
/// pages then name the same way.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Names {
    /// The directory relative file names were taken from.
    pub cwd: String,
    pub files: Vec<Vec<u8>>,
    pub file_paths: Vec<String>,
    /// Span id - 1 -> (file, line).
    pub spans: Vec<(u32, u32)>,
    /// A bit per span id (`State::retired`).
    pub retired: Vec<u64>,
}

/// The writer's [`Names`] now (`None`: no writer).
pub fn names() -> Option<Names> {
    with(|st| Names {
        cwd: st
            .cwd
            .as_ref()
            .map(|c| c.to_string_lossy().into_owned())
            .unwrap_or_default(),
        files: st.files.clone(),
        file_paths: st.file_paths.clone(),
        spans: st.spans.clone(),
        retired: st.retired.clone(),
    })
}

/// Take `n` as the writer's names, which must have none yet (a process
/// that has typeset nothing) and the same directory: `Err` says why not,
/// and changes nothing. Each line's span is its lowest live one, as
/// `span_id` and `move_lines` keep it.
pub fn restore_names(n: Names) -> Result<(), String> {
    with(|st| {
        if !st.files.is_empty() || !st.spans.is_empty() {
            return Err("the writer has names already".to_string());
        }
        let cwd = st
            .cwd
            .as_ref()
            .map(|c| c.to_string_lossy().into_owned())
            .unwrap_or_default();
        if cwd != n.cwd {
            return Err("another directory".to_string());
        }
        if n.files.len() != n.file_paths.len() || n.files.len() >= 0x7ffe {
            return Err("a names table that does not add up".to_string());
        }
        let nf = n.files.len() as u32;
        if n.spans.iter().any(|&(f, _)| f == 0 || f > nf) {
            return Err("a span of no file".to_string());
        }
        st.file_ids = n
            .files
            .iter()
            .enumerate()
            .map(|(i, f)| (f.clone(), i as u32 + 1))
            .collect();
        st.files = n.files;
        st.file_paths = n.file_paths;
        st.retired = n.retired;
        st.lines_before.clear();
        st.span_ids = SpanIndex::default();
        for (i, &(f, l)) in n.spans.iter().enumerate() {
            let id = i as u32 + 1;
            if !st.is_retired(id) {
                st.span_ids.insert_new(f, l, id);
            }
        }
        st.spans = n.spans;
        st.span_shifts.clear();
        st.span_shift_base = 0;
        Ok(())
    })
    .unwrap_or_else(|| Err("no writer".to_string()))
}

/// Lane REOPEN-2: a font resource as a reopen takes it back
/// ([`font_res`], [`restore_font_res`]).
#[derive(Clone, Debug)]
pub struct FontData {
    /// Its `info`, as JSON text.
    pub info: String,
    pub program: Arc<Vec<u8>>,
    pub format: String,
    pub problem: Option<String>,
}

/// The font resource of `key`, if the writer has it.
pub fn font_res(key: &[u8; 32]) -> Option<FontData> {
    with(|st| {
        st.fonts.get(key).map(|f| FontData {
            info: f.info.to_string(),
            program: f.program.clone(),
            format: f.format.to_string(),
            problem: f.problem.clone(),
        })
    })
    .flatten()
}

/// Take `d` as the font resource of `key` unless the writer has one
/// (a key is a description that depends on no engine state). `false`: it
/// cannot be taken (a format or info the writer does not know).
pub fn restore_font_res(key: &[u8; 32], d: &FontData) -> bool {
    let Some(format) = ["none", "type1", "truetype", "opentype", "type3"]
        .into_iter()
        .find(|f| *f == d.format)
    else {
        return false;
    };
    let Ok(info) = Json::parse(&d.info) else {
        return false;
    };
    with(|st| {
        st.fonts.entry(*key).or_insert_with(|| FontRes {
            info,
            program: d.program.clone(),
            format,
            problem: d.problem.clone(),
        });
    })
    .is_some()
}

/// The image resource of `key` (its `IMAGE` description, as JSON text).
pub fn image_res(key: &[u8; 32]) -> Option<String> {
    with(|st| st.images.get(key).map(|j| j.to_string())).flatten()
}

/// Take `info` as the image resource of `key` unless the writer has one.
pub fn restore_image_res(key: &[u8; 32], info: &str) -> bool {
    let Ok(j) = Json::parse(info) else {
        return false;
    };
    with(|st| {
        st.images.entry(*key).or_insert(j);
    })
    .is_some()
}

/// The `FONT` body of font `id` standing for `key` (without the program
/// when the reader holds it).
pub fn font_body(id: u32, key: &[u8; 32], held: bool) -> Option<Vec<u8>> {
    with(|st| {
        st.fonts.get(key).map(|f| {
            Font {
                id: id as u16,
                key: *key,
                info: f.info.clone(),
                program: if held {
                    Vec::new()
                } else {
                    f.program.as_ref().clone()
                },
            }
            .encode()
        })
    })
    .flatten()
}

/// The `IMAGE` body of image `id` standing for `key`.
pub fn image_body(id: u32, key: &[u8; 32]) -> Option<Vec<u8>> {
    with(|st| {
        st.images.get(key).map(|info| {
            let mut kv = vec![
                ("id".to_string(), Json::Int(id as i64)),
                ("key".to_string(), js(hex(key))),
            ];
            if let Json::Obj(rest) = info {
                kv.extend(rest.iter().cloned());
            }
            Json::Obj(kv).to_string().into_bytes()
        })
    })
    .flatten()
}

impl Globals {
    /// The source location the side table holds for node `p`: (span,
    /// column), `None` when it has none (or no display list is written).
    pub fn dl_node_loc(&self, p: i32) -> Option<(u32, u16)> {
        if !enabled() {
            return None;
        }
        let l = self.side_get(p);
        (loc_span(l) != 0).then(|| (loc_span(l), loc_col(l)))
    }
}

/// The span of `line` of the file TeX names `name` (made if new): the
/// diagnostics side channel's places travel as the pages' spans do.
pub fn span_for(name: &[u8], line: u32) -> Option<u32> {
    with(|st| {
        let f = st.file_id(name);
        st.span_id(f, line)
    })
    .filter(|&s| s != 0)
}

/// What the source position (span `s`, column `c`) names, which outlives the
/// span's number ([`SidePos`]).
pub(crate) fn span_place(s: u32, c: u16) -> SidePos {
    match span_location(s) {
        Some((f, l)) => SidePos::At(f, l, c),
        None => SidePos::Raw(0),
    }
}

/// The position [`span_place`] named, by the span there now.
pub(crate) fn place_span(p: SidePos) -> (u32, u16) {
    match p {
        SidePos::At(f, l, c) => (with(|st| st.span_id(f, l)).unwrap_or(0), c),
        SidePos::Raw(_) | SidePos::Here => (0, 0),
    }
}

/// Where span `s` is now: (file id, line).
pub fn span_location(s: u32) -> Option<(u32, u32)> {
    with(|st| st.spans.get((s as usize).checked_sub(1)?).copied()).flatten()
}

// ---------------------------------------------------------------------------
// forms written before S₀

/// A form the engine wrote before S₀ or the `.aux` point, as a persisted S₀
/// carries it (`host::prepare_s0`): the display list it was emitted as, and
/// the spans its items name by place (a process numbers its spans afresh).
///
/// pdfTeX writes a form once, after the first page that uses it, or at once
/// (`\immediate\pdfxform`: pgf's shadings and fadings, which a beamer theme
/// or `\usetikzlibrary{fadings}` makes in the preamble). A process that opens
/// a persisted S₀ starts after the preamble and never writes those, while
/// its pages draw them: it sends them from the file instead
/// ([`keep_forms`]), or its client draws those pages without them.
#[derive(Clone, Debug, PartialEq)]
pub struct KeptForm {
    /// The form's id (pdfTeX's `/Fm` n).
    pub index: u32,
    pub body: Vec<u8>,
    pub hash: [u8; 32],
    pub fonts: Vec<(u32, [u8; 32])>,
    pub images: Vec<(u32, [u8; 32])>,
    pub forms: Vec<u32>,
    /// The spans the body names: the id it has there, the file's name as
    /// TeX names it, the line.
    pub places: Vec<(u32, Vec<u8>, u32)>,
    /// What it reads of the state where it is drawn, and the forms it drew
    /// before they were known (`Memo::reads`, `Memo::deferred`): a page
    /// that draws it as a soft mask's group, or in a state it reads, asks
    /// (`interp::Env::form_reads`), and a process that opens S₀ never
    /// builds it.
    pub reads: u32,
    pub deferred: Vec<(u32, u32)>,
}

crate::codec_struct!(KeptForm {
    index,
    body,
    hash,
    fonts,
    images,
    forms,
    places,
    reads,
    deferred
});

thread_local! {
    /// The forms written by S₀ and by the `.aux` point (`dl_keep_forms_at`),
    /// by checkpoint, as `crate::diag` keeps the definition sites.
    static FORMS_AT: RefCell<Vec<(u64, Arc<Vec<KeptForm>>)>> = const { RefCell::new(Vec::new()) };
}

/// Beyond this many, [`FORMS_AT`] drops the checkpoints that are gone. Not
/// the oldest: every pass that reads a new `.aux` takes the `.aux` point
/// again, and the S₀ a later save stores can be older than any number of
/// them.
const FORMS_KEPT: usize = 8;

/// Keep `forms` for checkpoint `id`. `live`: the checkpoints there are.
fn keep_at(id: u64, forms: Vec<KeptForm>, live: impl FnOnce() -> HashSet<u64>) {
    FORMS_AT.with(|a| {
        let mut a = a.borrow_mut();
        a.retain(|(i, _)| *i != id);
        if a.len() >= FORMS_KEPT {
            let live = live();
            a.retain(|(i, _)| live.contains(i));
        }
        // (the same forms, as a rule: those the preamble wrote)
        let forms = match a.last() {
            Some((_, f)) if **f == forms => f.clone(),
            _ => Arc::new(forms),
        };
        a.push((id, forms));
    });
}

/// The forms written by checkpoint `id` (S₀ or the `.aux` point), as
/// [`Globals::dl_keep_forms_at`] kept them; `None` when it did not (which
/// is not "it wrote none": an S₀ stored so would open to pages that draw
/// forms nobody sends).
pub fn kept_forms_at(id: u64) -> Option<Vec<KeptForm>> {
    if !enabled() {
        return Some(vec![]);
    }
    FORMS_AT.with(|a| {
        a.borrow()
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, f)| f.as_ref().clone())
    })
}

/// A persisted S₀ was opened as checkpoint `id`, with the forms its
/// preamble wrote: they are S₀'s (for a later save of it), and they are
/// emitted before the first page or form this process ships
/// (`Globals::dl_send_kept_forms`), unless the engine writes them itself.
pub fn keep_forms(id: u64, forms: Vec<KeptForm>) {
    with(|st| {
        st.kept_reads = forms
            .iter()
            .map(|f| (f.index, (f.reads, Arc::new(f.deferred.clone()))))
            .collect();
        st.kept_pending = forms.clone();
        st.kept_forms = forms.iter().map(|f| (f.index, f.clone())).collect();
    });
    keep_at(id, forms, || HashSet::from([id]));
}

/// The display list's side table as a persisted S₀ carries it (v16), as
/// S₁ carries its own: each entry that names a span by its place (the
/// file's name as TeX names it, the line, the column), since a process
/// numbers its spans afresh; an entry that names none is blank. Without
/// it, the nodes the preamble made and a page ships (a box it saved, what
/// an error typeset before `\begin{document}`) had no source span in a
/// process that opened S₀, where a run from scratch gives them theirs
/// (lane fuzz-3).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SidePlaces {
    /// (name, line, column)
    pub places: Vec<(Vec<u8>, u32, u32)>,
    /// (`mem` location, index of its place)
    pub at: Vec<(u32, u32)>,
}

crate::codec_struct!(SidePlaces { places, at });

/// [`SidePlaces`] of the side table's nonzero entries `words` (location,
/// packed entry), by this process's spans.
pub fn side_places(words: impl Iterator<Item = (u32, u64)>) -> SidePlaces {
    let mut sp = SidePlaces::default();
    let mut index: HashMap<(Vec<u8>, u32, u32), u32> = HashMap::new();
    for (p, v) in words {
        let Some((name, line, col)) = entry_place(v) else {
            continue;
        };
        let n = sp.places.len() as u32;
        let k = *index
            .entry((name, line, col as u32))
            .or_insert_with_key(|k| {
                sp.places.push(k.clone());
                n
            });
        sp.at.push((p, k));
    }
    sp
}

impl Globals {
    /// Put back the side table a persisted S₀ carries ([`SidePlaces`]),
    /// with this process's spans for its places.
    pub(crate) fn dl_side_restore(&mut self, sp: &SidePlaces) {
        let entries: Vec<u64> = sp
            .places
            .iter()
            .map(|(name, line, col)| entry_at(name, *line, *col as u16).unwrap_or(0))
            .collect();
        for &(p, k) in &sp.at {
            if let Some(&v) = entries.get(k as usize) {
                self.side_set(p as i32, v);
            }
        }
    }
}

/// Every form the display list has emitted, each as it last emitted it,
/// by `/Fm` number ([`KeptForm`]): for S₁ (`host::s1::Head::forms`), whose
/// writer may hold another state than S₁'s when it stores it, so that the
/// reopen picks those written by S₁ ([`Globals::dl_keep_s1_forms`]). A
/// form's last emission is the live run's: pdfTeX writes a form once in a
/// run, and a run that restarts before that writes it again. With them,
/// the forms an opened S₀ or S₁ brought that this process has not built
/// (a reopen of a process that was itself reopened from S₁, with no fill
/// before its save: lane fuzz-4).
pub fn emitted_forms() -> Vec<KeptForm> {
    with(|st| {
        let mut n: Vec<u32> = st.memo.keys().filter(|k| k.0).map(|k| k.1).collect();
        n.extend(
            st.kept_forms
                .keys()
                .filter(|k| !st.memo.contains_key(&(true, **k))),
        );
        n.sort_unstable();
        n.into_iter().filter_map(|n| st.known_form(n)).collect()
    })
    .unwrap_or_default()
}

impl State {
    /// Form `/Fm<n>` as the display list last emitted it, else as an opened
    /// S₀ or S₁ brought it.
    fn known_form(&self, n: u32) -> Option<KeptForm> {
        self.kept_form(n)
            .or_else(|| self.kept_forms.get(&n).cloned())
    }

    /// Form `/Fm<n>` as the display list last emitted it.
    fn kept_form(&self, n: u32) -> Option<KeptForm> {
        let m = self.memo.get(&(true, n))?;
        let e = &m.emitted;
        let places = e
            .spans
            .iter()
            .filter_map(|&s| {
                let &(f, line) = self.spans.get((s as usize).checked_sub(1)?)?;
                let name = self.files.get((f as usize).checked_sub(1)?)?;
                Some((s, name.clone(), line))
            })
            .collect();
        Some(KeptForm {
            index: n,
            body: e.body.bytes().as_ref().clone(),
            hash: e.hash,
            fonts: e.fonts.clone(),
            images: e.images.clone(),
            forms: e.forms.clone(),
            places,
            reads: m.reads,
            deferred: m.deferred.as_ref().clone(),
        })
    }
}

impl Globals {
    /// At S₀ and the `.aux` point (checkpoint `id`): keep the forms the
    /// engine has written by now (pdfTeX's `is_obj_written`), each as the
    /// display list last emitted it, for a persisted S₀ ([`KeptForm`]).
    pub fn dl_keep_forms_at(&mut self, id: u64) {
        if !enabled() {
            return;
        }
        let forms = self.dl_written_forms();
        keep_at(id, forms, || {
            let mut live: HashSet<u64> = self.arena.checkpoint_ids().iter().copied().collect();
            live.extend(self.pending_ids());
            live
        });
    }

    /// The forms pdfTeX has written by now (`is_obj_written`), by `/Fm`
    /// number, oldest first.
    fn dl_written_form_ids(&self) -> Vec<u32> {
        // pdfTeX's list of form objects, newest first (`head_tab`,
        // `obj_link`); `obj_info` is the form's `/Fm` number
        let mut written = vec![];
        let head = (crate::generated::consts::obj_type_xform - 1) as usize;
        let mut k = self.head_tab[head];
        let mut left = self.obj_ptr.max(0) as usize + 1;
        while k > 0 && left > 0 && (k as usize) < self.obj_tab.len() {
            let o = &self.obj_tab[k as usize];
            if o.int2 > -1 {
                written.push(o.int0 as u32);
            }
            k = o.int1;
            left -= 1;
        }
        written.reverse();
        written
    }

    /// The forms pdfTeX has written by now, each as the display list last
    /// emitted it ([`KeptForm`]), or as the opened S₀ or S₁ brought it to a
    /// process that never builds it.
    fn dl_written_forms(&self) -> Vec<KeptForm> {
        let written = self.dl_written_form_ids();
        with(|st| written.iter().filter_map(|&n| st.known_form(n)).collect()).unwrap_or_default()
    }

    /// S₁ was loaded (`host::s1`) with `forms`, those its writer's display
    /// list had emitted when it stored it ([`emitted_forms`]): of them, the
    /// ones pdfTeX had written by S₁ go with S₀'s ([`keep_forms`]). This process never
    /// builds a form the old run wrote on a page before S₁, and a page after
    /// it that draws the form again asks what it reads (lane fuzz-4: taken
    /// for everything, a line width that differs from a new page's made the
    /// page incomplete), and its client may never have had it.
    pub fn dl_keep_s1_forms(&self, forms: &[KeptForm]) {
        if !enabled() || forms.is_empty() {
            return;
        }
        let written: HashSet<u32> = self.dl_written_form_ids().into_iter().collect();
        with(|st| {
            for f in forms {
                if written.contains(&f.index) && !st.kept_reads.contains_key(&f.index) {
                    st.kept_reads
                        .insert(f.index, (f.reads, Arc::new(f.deferred.clone())));
                    st.kept_pending.push(f.clone());
                    st.kept_forms.insert(f.index, f.clone());
                }
            }
        });
    }

    /// Emit the forms a persisted S₀ brought ([`keep_forms`]), once, before
    /// the first page or form this process ships: each one the engine has
    /// not emitted itself (a run from the format that followed a refused
    /// open writes them again), whose fonts and images are the ones it
    /// named. Its spans are this process's for the same places.
    fn dl_send_kept_forms(&mut self) {
        let Some(kept) = with(|st| std::mem::take(&mut st.kept_pending)) else {
            return;
        };
        for kf in kept {
            if with(|st| st.memo.contains_key(&(true, kf.index))).unwrap_or(true) {
                continue;
            }
            let same = kf.fonts.iter().all(|&(f, k)| self.dl_font_key(f) == k)
                && kf
                    .images
                    .iter()
                    .all(|&(n, k)| self.dl_image_key(n) == Some(k));
            if !same {
                continue;
            }
            let map: HashMap<u32, u32> = kf
                .places
                .iter()
                .map(|(s, name, line)| (*s, span_for(name, *line).unwrap_or(0)))
                .collect();
            let body = if map.iter().all(|(a, b)| a == b) {
                kf.body
            } else {
                let Ok(mut p) = Page::decode(StreamKind::Form, &kf.body) else {
                    continue;
                };
                for it in p.items.iter_mut() {
                    if let flashtex_display_list::page::Item::Span(s) = it {
                        let old = *s;
                        *s = map.get(&old).copied().unwrap_or(0);
                    }
                }
                p.encode()
            };
            let mut spans: Vec<u32> = vec![];
            for (s, _, _) in &kf.places {
                if let Some(&n) = map.get(s).filter(|&&n| n != 0) {
                    if !spans.contains(&n) {
                        spans.push(n);
                    }
                }
            }
            let e = Emitted {
                form: true,
                index: kf.index,
                body: Arc::new(Body::new(body)),
                hash: kf.hash,
                fonts: kf.fonts,
                images: kf.images,
                forms: kf.forms,
                spans,
            };
            with_sink(|s| s.emit(e));
        }
    }
}

/// Whether side-table entries `a` and `b` (of an old run's node and the
/// live run's) name the same place: the same column of the same (file,
/// line). Span ids are names, and a line can have more than one: an edit
/// retires the spans of the lines it replaced (`move_lines`) and the new
/// run gives that material a new span, so the convergence test meets the
/// old run's position under the retired span and the new run's under the
/// new one. Spans on one line stay on one line (`State::move_spans_of`
/// moves or keeps every span of a line alike), so a page that ships
/// either entry, now or after later edits, names the same place. Without
/// the writer (or a span it does not know) only equal entries are.
pub fn same_place(a: u64, b: u64) -> bool {
    if a == b {
        return true;
    }
    let (sa, sb) = (loc_span(a), loc_span(b));
    if loc_col(a) != loc_col(b) || sa == 0 || sb == 0 {
        return false;
    }
    with(|st| {
        let at = |s: u32| st.spans.get(s as usize - 1);
        at(sa).is_some() && at(sa) == at(sb)
    })
    .unwrap_or(false)
}

/// The place a side-table entry names, by name: (the file's name as TeX
/// read it, line, column), so that another process can name it again
/// ([`entry_at`]; a persisted body checkpoint, `host::s1`). `None`: no
/// span, or one this writer does not know.
pub fn entry_place(l: u64) -> Option<(Vec<u8>, u32, u16)> {
    let s = loc_span(l);
    if s == 0 {
        return None;
    }
    with(|st| {
        let &(f, line) = st.spans.get(s as usize - 1)?;
        let name = st.files.get((f as usize).checked_sub(1)?)?.clone();
        Some((name, line, loc_col(l)))
    })
    .flatten()
}

/// The side-table entry of this process for a place [`entry_place`] gave
/// (`None`: no writer here).
pub fn entry_at(name: &[u8], line: u32, col: u16) -> Option<u64> {
    with(|st| {
        let f = st.file_id(name);
        loc_pack(st.span_id(f, line), col)
    })
}

/// The absolute path of file id `f`.
pub fn file_path(f: u32) -> Option<String> {
    with(|st| st.file_paths.get((f as usize).checked_sub(1)?).cloned()).flatten()
}

/// Every file the writer has named: (id, absolute path).
pub fn files() -> Vec<(u32, String)> {
    with(|st| {
        st.file_paths
            .iter()
            .enumerate()
            .map(|(i, p)| (i as u32 + 1, p.clone()))
            .collect()
    })
    .unwrap_or_default()
}

/// The text the spans of the file at `path` (absolute, as [`files`] names
/// it) are numbered in now: the host's, after it moved them
/// (`host::resident`'s `move_spans`), or the engine's (`catch_up`).
pub fn set_span_text(path: &str, text: std::sync::Arc<Vec<u8>>) {
    with(|st| {
        st.span_texts.insert(path.to_string(), text);
    });
}

/// `path`'s spans are numbered in no text the host keeps: the engine's
/// own output (`host::resident`'s `remember_texts`).
pub fn forget_span_text(path: &str) {
    with(|st| {
        st.span_texts.remove(path);
    });
}

/// [`set_span_text`]'s text for `path`, if one was set.
pub fn span_text(path: &str) -> Option<std::sync::Arc<Vec<u8>>> {
    with(|st| st.span_texts.get(path).cloned()).flatten()
}

/// The run is about to read the user's file `name` (a journal path, as the
/// engine opened it) as `now`: if its spans are numbered in another text
/// (the host moved them at the compile's start to the file as it was then,
/// and it was saved again before the engine looked: lane edit-fuzz `it73`),
/// they move to `now`'s lines first (`line_change`), so that the spans the
/// run makes from `now` and the old run's moved ones agree. Without it the
/// next compile's `move_spans` moved both, the new ones a second time.
pub fn catch_up(name: &str, now: &std::sync::Arc<Vec<u8>>) {
    let known = |st: &mut State| name.starts_with('/') || st.cwd.is_some();
    let Some(path) = with(|st| known(st).then(|| st.absolute(name))).flatten() else {
        return;
    };
    let Some(had) = span_text(&path) else {
        return;
    };
    if std::sync::Arc::ptr_eq(&had, now) || had.as_slice() == now.as_slice() {
        return;
    }
    follow_text(&path, &had, now, None);
}

/// The spans of the file at `path` go from the lines of `old` to those of
/// `new`: by `edit` ([`move_lines`]'s lines), the one edit between them, or
/// where that is not known (`None`: the file as another program left it) by
/// what differs. The pages kept are the last complete compile's, so then its
/// spans go by what differs from its text wherever that places them: a file
/// cut and put back on disk before a run read it is no change to that run.
/// (The spans of the cut lines stayed where they were, so moving them by the
/// lines put back would send them past their own.)
pub fn follow_text(
    path: &str,
    old: &std::sync::Arc<Vec<u8>>,
    new: &std::sync::Arc<Vec<u8>>,
    edit: Option<(u32, u32, u32)>,
) {
    let file = |st: &State| st.file_paths.iter().position(|p| p == path);
    let (from, old_end, new_end) = edit.unwrap_or_else(|| crate::host::line_change(old, new));
    // (as many lines as before: every span stays on its line)
    if old_end != new_end {
        with(|st| {
            if let Some(f) = file(st).map(|i| i as u32 + 1) {
                st.keep_lines(f, old);
            }
        });
    }
    move_lines(path, from, old_end, new_end);
    with(|st| {
        if let Some(f) = file(st).map(|i| i as u32 + 1) {
            st.place_kept_lines(f, new, edit.is_none());
        }
    });
    set_span_text(path, new.clone());
}

/// A compile ran to its end: its pages are the ones kept from here on.
pub fn compile_ended() {
    with(|st| st.lines_before.clear());
}

/// The run reads the file `name` (a journal path) as a text whose lines from
/// `from` on are `delta` further along in the file (`system::read_as`): the
/// spans it makes name the file's lines. `None`: as it is.
pub fn read_as(to: Option<(&str, u32, i32)>) {
    with(|st| {
        st.read_as = to.map(|(name, from, delta)| ReadAs {
            path: st.absolute(name),
            from,
            delta,
        });
    });
    forget_file_cache();
}

/// The line of the file `name` that the run numbers `line` ([`read_as`]).
pub fn line_now(name: &str, line: u32) -> u32 {
    with(|st| match &st.read_as {
        Some(r) => r.line(&st.absolute(name), line),
        None => line,
    })
    .unwrap_or(line)
}

/// Lines of the file at `path` (absolute) changed: its old lines
/// `from..old_end` (1-based; `old_end` exclusive) are now `from..new_end`.
/// Spans on later lines move with their lines, so that pages kept from
/// before the edit still point at their source; spans inside the change
/// keep their line but are no longer given to new material, which gets
/// spans of its own.
pub fn move_lines(path: &str, from: u32, old_end: u32, new_end: u32) {
    with(|st| {
        let Some(f) = st.file_paths.iter().position(|p| p == path) else {
            return;
        };
        st.move_spans_of(f as u32 + 1, from, old_end, new_end);
    });
    forget_file_cache();
}

impl State {
    /// The lines of file `f`'s spans in `text`, unless kept since the last
    /// compile that ran to its end (`follow_text`).
    fn keep_lines(&mut self, f: u32, text: &std::sync::Arc<Vec<u8>>) {
        let spans = &self.spans;
        self.lines_before.entry(f).or_insert_with(|| {
            let of_f = spans.iter().enumerate().filter(|(_, at)| at.0 == f);
            let lines = of_f.map(|(i, at)| (i as u32 + 1, at.1)).collect();
            (text.clone(), lines)
        });
    }

    /// The spans `keep_lines` found in file `f`, on their lines there if
    /// `now` is that text again. Else, with `differs`, each on a line that
    /// `now` still has goes to it; those inside what differs stay where the
    /// moves since put them, as do the spans made since.
    fn place_kept_lines(&mut self, f: u32, now: &[u8], differs: bool) {
        let Some((text, lines)) = self.lines_before.get(&f) else {
            return;
        };
        let (from, old_end, new_end) = if text.as_slice() == now {
            (u32::MAX, u32::MAX, u32::MAX)
        } else if differs {
            crate::host::line_change(text, now)
        } else {
            return;
        };
        for &(id, line) in lines {
            if line < from {
                self.spans[id as usize - 1].1 = line;
            } else if line >= old_end {
                self.spans[id as usize - 1].1 = line - old_end + new_end;
            }
        }
        self.span_ids.clear_from(f, 0);
        for id in 1..=self.spans.len() as u32 {
            let (file, line) = self.spans[id as usize - 1];
            if file == f && !self.is_retired(id) {
                self.span_ids.insert_new(f, line, id);
            }
        }
    }

    /// `move_lines` for file `f`. Every span of the file on a line from
    /// `from` on is retired (before `old_end`) or moved (from `old_end` on,
    /// to a line from `new_end` on), and no other span's line is that high,
    /// so only those spans' keys change: they are taken out of `span_ids`
    /// and the moved ones put back, in span order (the lowest span of a
    /// line keeps it, as when the whole table was rebuilt). A long document
    /// rebuilt the table at every keystroke (lane P4-SPLIT-LATENCY), and
    /// at every change of a file no span names a moved line of.
    ///
    /// Each key of the file from `from` on names a span on that line (keys
    /// only ever name a span where it is), so they all go, and the moved
    /// spans that are not retired take their new lines in span order.
    fn move_spans_of(&mut self, f: u32, from: u32, old_end: u32, new_end: u32) {
        let delta = new_end as i64 - old_end as i64;
        if delta != 0 {
            self.span_shifts.push((f, old_end, delta));
            if self.span_shifts.len() > SPAN_SHIFT_LOG {
                // (a reader this far behind is sent every moved span instead)
                let drop = self.span_shifts.len() - SPAN_SHIFT_LOG / 2;
                self.span_shifts.drain(..drop);
                self.span_shift_base += drop as u64;
            }
        }
        self.span_ids.clear_from(f, from);
        for i in 0..self.spans.len() {
            let (file, line) = self.spans[i];
            if file != f || line < from {
                continue;
            }
            let id = i as u32 + 1;
            if line < old_end {
                self.retire(id);
            } else {
                let line = (line as i64 + delta).max(1) as u32;
                self.spans[i].1 = line;
                if !self.is_retired(id) {
                    self.span_ids.insert_new(f, line, id);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// the side table: `Globals::dl_side`, indexed like `mem`
//
// The side table is an array of the word space (changes/displaylist.ch), so
// checkpoints keep it as they keep `mem`: as the words that changed since the
// last checkpoint, within the undo logs' budget (DESIGN.md §5.2). It used to
// be a copy-on-write table of 16 KB chunks outside the space, which every
// checkpoint shared and every page copied chunk by chunk: 126 MB for the
// 92 checkpoints of full-10, and several GB on 1,000 pages, outside the
// budget (docs/evidence/p4-memory-2026-09-30/).

/// A checkpoint was restored: forget what was cached from the engine state
/// it replaces (the side table itself is restored with the word space).
pub fn restored() {
    if !enabled() {
        return;
    }
    forget_engine_state();
}

/// A new job starts in this thread (`crate::pdftex::reset_state`): font,
/// image and string numbers start again.
pub fn engine_reset() {
    if !enabled() {
        return;
    }
    forget_engine_state();
    // (a new job: what the font keys were made from is vouched for again)
    with(|st| st.compile += 1);
}

/// The most mapped fonts' keys kept across restores (`State::font_memo`).
const FONT_MEMO_MAX: usize = 4096;

/// A compile (`incr::Session::compile`) until the guard is dropped. Made
/// inside the check the compile starts with (`fswatch::check`): the mapped
/// fonts' keys kept from before hold in this compile where what they were
/// made from is as it was -- the font file's lookup finds the same file
/// (by its proof, `lookupproof`, else made again, as the journal's check
/// makes the run's lookups) and the file has the signature it had before
/// its program was read (as the watches vouch for it). Anything else is
/// made again. Restores within the compile keep them: the compile is taken
/// as of its check, as the journal's check takes the engine's own reads.
/// Work between compiles makes its keys again.
///
/// A font whose lookup finds another file now, or whose file holds another
/// program (or the encoding file its map entry names, or the PK file of a
/// Type 3 font: `KeyFile`), has another key, also on the pages shipped before where the
/// compile restarts, which it does not ship again (lane INCR-AUDIT-3: no
/// journal lists the font files, which pdfTeX reads only as the PDF ends):
/// [`CompileScope::font_changed`] says so, and the compile runs from the
/// format.
pub fn compile_scope() -> CompileScope {
    if !enabled() {
        return CompileScope {
            on: false,
            changed: None,
        };
    }
    CompileScope {
        on: true,
        changed: vouch_for_fonts(),
    }
}

/// [`compile_scope`]'s work: a new compile, with the kept keys that hold in
/// it, and why the pages shipped before hold a stale one. (No guard is made
/// here: dropping one ends the compile it vouched for.)
fn vouch_for_fonts() -> Option<String> {
    let now = FontsFor {
        made: with(|st| st.fonts_made)?,
        resolver: crate::lookupproof::generation(),
        output_directory: crate::system::output_directory(),
    };
    let asked = with(|st| st.fonts_asked.take()).flatten();
    if let Some((a, _)) = asked.filter(|(a, f)| *f == now && a.holds()) {
        with(|st| {
            st.compile += 1;
            for m in st.font_memo.values_mut() {
                m.compile = st.compile;
            }
            st.fonts_asked = Some((a, now));
        });
        return None;
    }
    let recording = crate::fswatch::record();
    let (mut memo, mut type3, mut type3_encs) = with(|st| {
        st.compile += 1;
        (
            std::mem::take(&mut st.font_memo),
            std::mem::take(&mut st.type3_files),
            std::mem::take(&mut st.type3_encs),
        )
    })?;
    if memo.len() > FONT_MEMO_MAX {
        memo.clear();
    }
    if type3.len() > FONT_MEMO_MAX {
        type3.clear();
    }
    if type3_encs.len() > FONT_MEMO_MAX {
        type3_encs.clear();
    }
    let mut verify = crate::lookupproof::Verifier::new();
    let mut changed = None;
    // (an encoding or a PK file found anew, or holding other bytes)
    type3.retain(|(name, dpi), k| {
        // (`find_type3` looks on the disk itself)
        crate::fswatch::spoil();
        let same = KeyFile::of(find_type3(name, *dpi)) == *k;
        if !same {
            changed.get_or_insert_with(|| {
                format!("{}: the PK font changed", String::from_utf8_lossy(name))
            });
        }
        same
    });
    // (an encoding many fonts name is looked at once, and its lookup, like
    // a font program's below, made again only where the directories it
    // depends on changed: every keystroke comes through here)
    let mut encs: HashMap<String, KeyFile> = HashMap::new();
    let mut enc_same = |verify: &mut crate::lookupproof::Verifier, name: &str, was: &KeyFile| {
        if let Some(k) = encs.get(name) {
            return k == was;
        }
        let k = KeyFile::of(verify.lookup_again_deps(&lookup_of(name, Format::Enc)).0);
        let same = k == *was;
        encs.insert(name.to_string(), k);
        same
    };
    type3_encs.retain(|name, k| {
        let same = enc_same(&mut verify, name, k);
        if !same {
            changed.get_or_insert_with(|| format!("{name}: the encoding file changed"));
        }
        same
    });
    memo.retain(|_, m| {
        if let Some((name, k)) = &m.enc {
            if !enc_same(&mut verify, name, k) {
                changed.get_or_insert_with(|| format!("{name}: the encoding file changed"));
                return false;
            }
        }
        let Some((name, format, found, sig)) = &m.file else {
            return true;
        };
        if verify.lookup_again_deps(&lookup_of(name, *format)).0 != *found {
            changed.get_or_insert_with(|| format!("{name}: another font file is found"));
            return false;
        }
        // (a racy or missing signature equals nothing)
        let Some(p) = found.as_deref() else {
            return true;
        };
        if sig.is_some() && crate::fswatch::sig(p) == *sig {
            return true;
        }
        // (one that only moved holds the same program: the key holds, and
        // is kept with the signature taken before that read, so that a
        // later change is seen too; review of #3136)
        match read_program(p) {
            Some((_, sha, now)) if sha == m.sha => {
                if let Some(f) = m.file.as_mut() {
                    f.3 = Some(now);
                }
                true
            }
            _ => {
                changed.get_or_insert_with(|| format!("{name}: the font file changed"));
                false
            }
        }
    });
    let asked = recording.finish().filter(|a| !a.racy && changed.is_none());
    with(|st| {
        for m in memo.values_mut() {
            m.compile = st.compile;
        }
        st.font_memo = memo;
        st.type3_files = type3;
        st.type3_encs = type3_encs;
        st.fonts_asked = asked.map(|a| (a, now));
    });
    changed
}

/// [`compile_scope`]'s guard: the compile's end.
pub struct CompileScope {
    /// The writer is on: the drop ends the compile.
    on: bool,
    changed: Option<String>,
}

impl CompileScope {
    /// A font program a page was shipped with is not the one the writer
    /// would read now (`compile_scope`): why.
    pub fn font_changed(&self) -> Option<&str> {
        self.changed.as_deref()
    }
}

impl Drop for CompileScope {
    fn drop(&mut self) {
        if self.on {
            with(|st| st.compile += 1);
        }
    }
}

/// The parts of a mapped font's map entry (`None`: no entry) that its key
/// and its description are made from, as the key of `State::font_memo`.
fn font_ident(fm: Option<&crate::pdftex::mapfile::FmEntry>) -> Vec<u8> {
    let mut v = Vec::with_capacity(64);
    let Some(fm) = fm else {
        return v;
    };
    v.push(1);
    let mut bytes = |b: Option<&[u8]>| match b {
        None => v.push(0),
        Some(b) => {
            v.push(1);
            v.extend_from_slice(&(b.len() as u32).to_le_bytes());
            v.extend_from_slice(b);
        }
    };
    bytes(Some(&fm.tfm_name));
    bytes(fm.ps_name.as_deref());
    bytes(fm.encname.as_deref());
    bytes(fm.ff_name.as_deref());
    match &fm.subfont {
        None => v.push(0),
        Some(c) => {
            v.push(1);
            v.extend_from_slice(&(c.len() as u32).to_le_bytes());
            for x in c {
                v.extend_from_slice(&x.to_le_bytes());
            }
        }
    }
    for x in [fm.fd_flags, fm.slant, fm.extend] {
        v.extend_from_slice(&x.to_le_bytes());
    }
    v.extend_from_slice(&fm.typ.to_le_bytes());
    v.extend_from_slice(&fm.pid.to_le_bytes());
    v.extend_from_slice(&fm.eid.to_le_bytes());
    v
}

/// Keep `job` (`State::waiting`) when its display list `m` has an
/// ExtGState read from an object, or `unwritten`, it draws a form pdfTeX
/// has not written yet; it replaces what waited for the same stream.
fn dl_wait(mut job: Job, m: &Memo, unwritten: bool) {
    job.forms = unwritten;
    let waits = unwritten || m.queries.iter().any(|(_, a)| a.obj().is_some());
    with(|st| {
        st.waiting.retain(|j| (j.form, j.id) != (job.form, job.id));
        if waits {
            st.waiting.push(job);
        }
    });
}

fn forget_engine_state() {
    with(|st| {
        st.font_keys.clear();
        st.image_keys.clear();
        st.widths.clear();
        st.advances.clear();
        st.font_kinds.clear();
        st.capture = None;
        st.writing = None;
        st.group_form = None;
        // (what waits for a form waits in the run restored over; what read
        // an ExtGState from an object is kept: `State::waiting`)
        let memo = &st.memo;
        st.waiting.retain_mut(|j| {
            j.forms = false;
            memo.get(&(j.form, j.id)).is_some_and(|m| {
                m.digest == j.digest && m.queries.iter().any(|(_, a)| a.obj().is_some())
            })
        });
    });
    forget_file_cache();
    HYPH_ON.store(false, Ordering::Relaxed);
    ALLOC.store(NODE, Ordering::Relaxed);
}

fn forget_file_cache() {
    LAST_NAME.store(-1, Ordering::Relaxed);
}
// hooks (changes/displaylist.ch) and taps (pdfshipoutbegin/end, write_pdf)

/// The innermost file's name string and line, and their span (a cache:
/// the span changes when the line does; -1 after a restore, which may give
/// string numbers to other names).
static LAST_NAME: AtomicI32 = AtomicI32::new(-1);
static LAST_LINE: AtomicU32 = AtomicU32::new(0);
static LAST_SPAN: AtomicU32 = AtomicU32::new(0);
/// Where `dl_here` last found the innermost input level that reads a file
/// line, as an index of `input_stack` (a hint: `Globals::file_level`
/// checks it against the state before it uses it).
static FILE_LEVEL: AtomicUsize = AtomicUsize::new(usize::MAX);
/// What the allocation being made is: [`NODE`] (noted), or, between
/// `dl_token_begin` and `dl_token_end`, [`NOT_A_NODE`], or, between
/// `dl_list_token_begin` and `dl_token_end`, [`LIST_TOKEN`]: neither is a
/// node of a list TeX ships.
static ALLOC: AtomicU8 = AtomicU8::new(NODE);
const NODE: u8 = 0;
/// Not noted at all (`back_input`'s token, the condition stack's node).
const NOT_A_NODE: u8 = 1;
/// A token of a token list (`store_new_token`, `fast_store_new_token`): not
/// noted, but it looks for newer work as a node's allocation does (in a
/// stretch of expansion, \csname's characters and `\the`'s tokens may be the
/// only allocations).
const LIST_TOKEN: u8 = 2;
/// While `hyphenate` rebuilds a word: HYPH_ON, and the word's place.
static HYPH_ON: AtomicBool = AtomicBool::new(false);
static HYPH_LOC: AtomicU64 = AtomicU64::new(0);

impl Globals {
    /// The side table's entry for `mem` location `p` (0 outside it).
    #[inline(always)]
    fn side_get(&self, p: i32) -> Loc {
        match self.dl_side.get(p as u32 as usize) {
            Some(w) => w.0,
            None => 0,
        }
    }

    /// Set the side table's entry for `mem` location `p`, through the word
    /// space's write barrier; an unchanged entry is not written.
    #[inline(always)]
    fn side_set(&mut self, p: i32, v: Loc) {
        let i = p as u32 as usize;
        if i < self.dl_side.len() && self.dl_side[i].0 != v {
            self.dl_side[i] = crate::generated::types::memory_word(v);
        }
    }

    /// BOX-MEMO's spans (docs/design/engine-v2/BOX-MEMO.md §19): node `p`'s
    /// source position by what it names, the file and line of its span and
    /// its column, so that a replay can give a rebuilt node the position the
    /// normal path gave it (a span's nodes are made at many places of its
    /// file). A span id is the live span of a (file, line) when it is made,
    /// and an edit replaces it: the line is what stays.
    pub(crate) fn dl_side_pos(&self, p: i32) -> SidePos {
        Self::dl_loc_pos(self.side_get(p))
    }

    /// Where TeX is reading, as [`Globals::dl_side_pos`] names the position
    /// of a node made now.
    pub(crate) fn dl_here_pos(&mut self) -> SidePos {
        if !enabled() {
            return SidePos::Raw(0);
        }
        Self::dl_loc_pos(self.dl_here())
    }

    fn dl_loc_pos(v: Loc) -> SidePos {
        let s = loc_span(v);
        if s == 0 {
            return SidePos::Raw(v);
        }
        match with(|st| st.spans.get(s as usize - 1).copied()).flatten() {
            Some((f, l)) => SidePos::At(f, l, loc_col(v)),
            None => SidePos::Raw(v),
        }
    }

    /// Give node `p` the position `v` names now ([`Globals::dl_side_pos`]).
    pub(crate) fn dl_side_put(&mut self, p: i32, v: SidePos) {
        let loc = match v {
            SidePos::Raw(x) => x,
            SidePos::Here => self.dl_here(),
            SidePos::At(f, l, c) => {
                let s = with(|st| st.span_id(f, l)).unwrap_or(0);
                loc_pack(s, c)
            }
        };
        self.side_set(p, loc);
    }
}

/// A node's source position kept outside the word space
/// ([`Globals::dl_side_pos`]): the packed value when it names no span, else
/// the span's file and line and the column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SidePos {
    Raw(u64),
    At(u32, u32, u16),
    /// Where TeX is reading when the position is put back.
    Here,
}

impl Globals {
    /// `dl_new_node(p)`: node (or token) `p` was just allocated.
    #[inline(always)]
    pub fn dl_new_node(&mut self, p: i32) {
        // Tokens stored while a definition, a macro's arguments or a token
        // list are scanned (`scanner_status` other than `normal`) never
        // become nodes; they are most of the allocations, so they are
        // skipped before anything else is looked at. So are the
        // allocations between `dl_token_begin` and `dl_token_end`.
        if self.scanner_status == 0 && enabled() {
            match ALLOC.load(Ordering::Relaxed) {
                NODE => self.dl_note_node(p),
                LIST_TOKEN => self.dl_list_token_poll(),
                _ => {}
            }
        }
    }

    /// `back_input` allocates its token, `conditional` its condition-stack
    /// node (changes/displaylist.ch): neither becomes part of a list TeX
    /// ships, so neither needs a source position. The side table's entry
    /// of the location keeps whatever it held; the location is noted again
    /// when it is next allocated as a node, before anything reads it.
    #[inline(always)]
    pub fn dl_token_begin(&mut self) {
        ALLOC.store(NOT_A_NODE, Ordering::Relaxed);
    }

    /// `store_new_token` and `fast_store_new_token` allocate a token of a
    /// token list (changes/displaylist.ch): never a node of a list TeX
    /// ships (tokens and character nodes share `get_avail`'s one-word
    /// nodes, and a character node is noted when it is allocated).
    #[inline(always)]
    pub fn dl_list_token_begin(&mut self) {
        ALLOC.store(LIST_TOKEN, Ordering::Relaxed);
    }

    #[inline(always)]
    pub fn dl_token_end(&mut self) {
        ALLOC.store(NODE, Ordering::Relaxed);
    }

    /// Out of line: `get_avail` is part of nearly every hot routine, and
    /// one that holds a thread-local's address asks for it at each call.
    #[inline(never)]
    fn dl_list_token_poll(&mut self) {
        self.flashtex_preempt_poll();
    }

    #[inline(never)]
    fn dl_note_node(&mut self, p: i32) {
        // (newer work for the host: `Globals::flashtex_preempt_poll`, here
        // because nodes are allocated everywhere, the output routine too)
        self.flashtex_preempt_poll();
        let v = if HYPH_ON.load(Ordering::Relaxed) {
            HYPH_LOC.load(Ordering::Relaxed)
        } else if self.output_active {
            // Material the output routine makes (running heads, the page's
            // own boxes) has no place in the source.
            0
        } else {
            self.dl_here()
        };
        self.side_set(p, v);
    }

    /// The source position TeX is reading at: the span of the innermost open
    /// file's line, and the column after the last character read from it.
    fn dl_here(&mut self) -> Loc {
        let level = self.in_open;
        if level <= 0 {
            return 0;
        }
        let name = self.full_source_filename_stack[level as usize];
        if name == 0 {
            return 0;
        }
        let line = self.line.max(0) as u32;
        // The innermost input level that reads a file line.
        let is_file =
            |r: &crate::generated::types::in_state_record| r.state_field != 0 && r.name_field > 17;
        let rec = if is_file(&self.cur_input) {
            Some(self.cur_input)
        } else {
            self.file_level(&FILE_LEVEL, is_file)
        };
        let col = match rec {
            Some(r) if r.loc_field > r.start_field => {
                ((r.loc_field - r.start_field - 1).min(NO_COLUMN as i32 - 1)) as u16
            }
            Some(_) => 0,
            None => NO_COLUMN,
        };
        let span = if LAST_NAME.load(Ordering::Relaxed) == name
            && LAST_LINE.load(Ordering::Relaxed) == line
        {
            LAST_SPAN.load(Ordering::Relaxed)
        } else {
            let bytes = self.str_bytes(name);
            let s = with(|st| {
                let f = st.file_id(&bytes);
                let line = st.line_now(f, line);
                st.span_id(f, line)
            })
            .unwrap_or(0);
            LAST_NAME.store(name, Ordering::Relaxed);
            LAST_LINE.store(line, Ordering::Relaxed);
            LAST_SPAN.store(s, Ordering::Relaxed);
            s
        };
        loc_pack(span, col)
    }

    /// The innermost level of `input_stack` (below `cur_input`) for which
    /// `is_file` holds: what walking the stack down from its top finds,
    /// without the walk when the level found last time is still that level.
    ///
    /// Every level whose state is not `token_list` is one that
    /// `begin_file_reading` pushed (or the bottom level), and
    /// `begin_file_reading` gives it `index:=in_open` after
    /// `incr(in_open)`, which `end_file_reading` takes back (§328, §329):
    /// the open levels carry the indexes 1 to `in_open` in stack order. So
    /// a level below the top whose state is not `token_list` and whose
    /// index is `in_open` has no such level above it but `cur_input`, and
    /// if `is_file` holds for it, it is the level the walk finds (the walk
    /// skips token lists, whose state is `token_list`). The hint is checked
    /// against the state as it is now, so a restore or anything else that
    /// moved the stack since leaves the result exact.
    /// `hint` is the caller's own (each `is_file` its own).
    #[inline]
    pub(crate) fn file_level(
        &self,
        hint: &AtomicUsize,
        is_file: impl Fn(&crate::generated::types::in_state_record) -> bool,
    ) -> Option<crate::generated::types::in_state_record> {
        let top = self.input_ptr.max(0) as usize;
        let k = hint.load(Ordering::Relaxed);
        if k < top {
            let r = self.input_stack[k];
            if r.state_field != crate::generated::consts::token_list
                && r.index_field == self.in_open
                && is_file(&r)
            {
                return Some(r);
            }
        }
        let k = (0..top).rev().find(|&k| is_file(&self.input_stack[k]))?;
        hint.store(k, Ordering::Relaxed);
        Some(self.input_stack[k])
    }

    /// `dl_copy(r, p)`: node `r` is a copy of node `p` (`copy_node_list`).
    #[inline(always)]
    pub fn dl_copy(&mut self, r: i32, p: i32) {
        if enabled() {
            let v = self.side_get(p);
            self.side_set(r, v);
        }
    }

    /// `dl_hyph_begin(ha)`: `hyphenate` is about to rebuild the word that
    /// starts at node `ha`.
    pub fn dl_hyph_begin(&mut self, ha: i32) {
        if enabled() {
            HYPH_LOC.store(self.side_get(ha), Ordering::Relaxed);
            HYPH_ON.store(true, Ordering::Relaxed);
        }
    }

    pub fn dl_hyph_end(&mut self) {
        if enabled() {
            HYPH_ON.store(false, Ordering::Relaxed);
        }
    }

    /// `dl_node(p)`: the traversal is about to output node `p`.
    #[inline(always)]
    pub fn dl_node(&mut self, p: i32) {
        if enabled() {
            self.dl_mark(p);
        }
    }

    #[inline(never)]
    fn dl_mark(&mut self, p: i32) {
        let pdf_ptr = self.pdf_ptr;
        with(|st| {
            let loc = self.side_get(p);
            if loc == 0 {
                return;
            }
            let Some(cap) = st.capture.as_ref() else {
                return;
            };
            if loc == cap.last_loc {
                return;
            }
            let offset = cap.bytes.len() as i64 + (pdf_ptr - cap.buf_start) as i64;
            let span = loc_span(loc);
            let cap = st.capture.as_mut().unwrap();
            cap.last_loc = loc;
            cap.markers.push(Marker {
                offset: offset.clamp(0, u32::MAX as i64) as u32,
                span,
                col: loc_col(loc),
            });
        });
    }
}

/// The PDF buffer is about to be written out (`write_pdf`, `write_zip`):
/// the bytes of a stream being captured are taken first.
pub fn tap(g: &Globals) {
    if !enabled() {
        return;
    }
    with(|st| {
        if let Some(cap) = st.capture.as_mut() {
            let (a, b) = (cap.buf_start.max(0) as usize, g.pdf_ptr.max(0) as usize);
            if a < b {
                let buf = if g.pdf_buf_is_os {
                    &g.pdf_os_buf
                } else {
                    &g.pdf_op_buf
                };
                cap.bytes.extend(buf[a..b].iter().map(|&x| x as u8));
            }
            cap.buf_start = 0;
        }
    });
}

impl Globals {
    /// From `pdfshipoutbegin`: the page's (or form's) content stream starts.
    pub fn dl_shipout_begin(&mut self, shipping_page: bool) {
        crate::host::passreport::shipping(self);
        if !enabled() {
            return;
        }
        // A page's index is the number of pages shipped before it:
        // `total_pages`, which `pdf_ship_out` increments after the page's
        // stream, and which a restored checkpoint carries.
        let id = if shipping_page {
            self.total_pages.max(0) as u32
        } else {
            self.obj_tab[self.pdf_cur_form as usize].int0 as u32
        };
        let draft = self.fixed_pdf_draftmode != 0;
        let start = self.pdf_ptr;
        with(|st| {
            let group = st.group_form.take() == Some(id) && !shipping_page;
            st.capture = Some(Capture {
                group,
                form: !shipping_page,
                id,
                bytes: Vec::with_capacity(1 << 16),
                buf_start: start,
                markers: Vec::new(),
                last_loc: 0,
                draft,
            });
        });
    }

    /// From `pdfshipoutend`: the stream is complete (`pdf_end_text` has run).
    pub fn dl_shipout_end(&mut self, shipping_page: bool) {
        if !enabled() {
            return;
        }
        tap(self);
        let Some(Some(cap)) = with(|st| st.capture.take()) else {
            return;
        };
        if cap.form == shipping_page {
            return; // not the stream that began (cannot happen in pdfTeX)
        }
        self.dl_emit(cap);
    }

    fn dl_emit(&mut self, cap: Capture) {
        let _m = crate::memstat::scope(crate::memstat::tag::DL);
        let t_emit = std::time::Instant::now();
        let saved_scaled_out = self.scaled_out;
        // (a persisted S₀'s forms, before this process's first stream)
        self.dl_send_kept_forms();
        let kind = if cap.form {
            StreamKind::Form
        } else {
            StreamKind::Page
        };
        // The box: MediaBox [0 0 w h] (pdf_print_mag_bp) or BBox [0 0 w h+d]
        // (pdf_print_bp), as the numbers pdfTeX prints.
        let (wsp, hsp) = if cap.form {
            (
                self.pdf_xform_width,
                self.pdf_xform_height + self.pdf_xform_depth,
            )
        } else {
            (self.cur_page_width, self.cur_page_height)
        };
        let mag = self.eqtb[MAG_LOC - 1].int();
        let (bw, bh) = if cap.form {
            (self.dl_bp(wsp), self.dl_bp(hsp))
        } else {
            (self.dl_mag_bp(wsp, mag), self.dl_mag_bp(hsp, mag))
        };
        let ctm = if !cap.form && mag != 1000 {
            let m = Fx::from_int(mag as i64).mul_div(1, 1000);
            Mat([m, Fx::ZERO, Fx::ZERO, m, Fx::ZERO, Fx::ZERO])
        } else {
            Mat::IDENTITY
        };
        let prefix = if self.pdf_resname_prefix != 0 {
            self.str_bytes(self.pdf_resname_prefix)
        } else {
            Vec::new()
        };
        // What the page carries besides its content (independent of it):
        // the counts and the links (`dl_links` reads pdfTeX's lists).
        let mut frame = Page::new(kind, cap.id);
        // (in the digest, with the frame)
        if cap.group {
            frame.flags |= flags::GROUP;
        }
        frame.width = wsp;
        frame.height = hsp;
        frame.pdf_box = [0.0, 0.0, bw.to_f64(), bh.to_f64()];
        // The top of the box, which page space is measured down from
        // (spec §4.2): pdfTeX's page height, or the top of the MediaBox
        // `\pdfpageattr` gives the page.
        let mut top = bh;
        let mut rotate_inherited = false;
        if !cap.form {
            for k in 0..10 {
                frame.counts[k] = self.eqtb[COUNT_BASE + k - 1].int();
            }
            self.dl_links(&mut frame, mag);
            let boxes = self.dl_page_boxes(bw, bh);
            match boxes.media {
                Some(m) => {
                    frame.pdf_box = m.map(Fx::to_f64);
                    top = m[3];
                }
                None => {
                    frame.flags |= flags::INCOMPLETE;
                    frame.unsupported.push("page /MediaBox".to_string());
                }
            }
            if let Some(why) = boxes.problem {
                frame.flags |= flags::INCOMPLETE;
                frame.unsupported.push(why.to_string());
            }
            frame.flags |= flags::rotate(boxes.rotate);
            rotate_inherited = boxes.rotate_inherited;
            // The links and destinations are pdfTeX's, measured down from
            // its own page height: from the box's top instead.
            let d = (top - bh).to_sp() as i32;
            if d != 0 {
                for l in &mut frame.links {
                    l.rect[1] = l.rect[1].saturating_add(d);
                    l.rect[3] = l.rect[3].saturating_add(d);
                }
                for x in &mut frame.dests {
                    // (only the words pdfTeX writes for the kind: `dl_links`)
                    if matches!(x.kind, 0 | 2 | 5 | 7) {
                        x.rect[1] = x.rect[1].saturating_add(d);
                    }
                    if x.kind == 7 {
                        x.rect[3] = x.rect[3].saturating_add(d);
                    }
                }
            }
        }
        // Everything the display list is a function of, but the engine's
        // answers to the interpreter (`Memo::queries`) and the resource keys.
        let digest = {
            let mut m: Vec<u8> = Vec::with_capacity(256 + cap.markers.len() * 10);
            m.push(cap.form as u8);
            m.push(cap.draft as u8);
            m.extend(cap.id.to_le_bytes());
            for v in [bw.0, bh.0, top.0]
                .into_iter()
                .chain(ctm.0.iter().map(|f| f.0))
            {
                m.extend(v.to_le_bytes());
            }
            m.push(rotate_inherited as u8);
            m.extend((prefix.len() as u64).to_le_bytes());
            m.extend(&prefix);
            for mk in &cap.markers {
                m.extend(mk.offset.to_le_bytes());
                m.extend(mk.span.to_le_bytes());
                m.extend(mk.col.to_le_bytes());
            }
            m.extend(frame.encode());
            let (a, b) = (
                crate::persist::hash128(&m),
                crate::persist::hash128(&cap.bytes),
            );
            [a[0], a[1], b[0], b[1]]
        };
        let job = Job {
            form: cap.form,
            id: cap.id,
            draft: cap.draft,
            bytes: cap.bytes,
            markers: cap.markers,
            kind,
            bh: top,
            ctm,
            prefix,
            frame,
            wsp,
            hsp,
            digest,
            forms: false,
            rotate_inherited,
        };
        // (FLASHTEX_NO_DL_MEMO=1 builds every display list, for A/B)
        static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let off = *OFF.get_or_init(|| std::env::var_os("FLASHTEX_NO_DL_MEMO").is_some());
        let memo = with(|st| st.memo.get(&(job.form, job.id)).cloned())
            .flatten()
            .filter(|_| !off);
        if let Some(m) = memo.filter(|m| m.digest == digest) {
            let holds = self.dl_memo_holds(&m, &job.prefix);
            self.scaled_out = saved_scaled_out;
            if holds {
                EMIT_NS.with(|c| c.set(c.get() + t_emit.elapsed().as_nanos() as u64));
                let unwritten = self.dl_draws_unwritten(&m);
                dl_wait(job, &m, unwritten);
                with_sink(|s| s.emit(m.emitted));
                if cap.form {
                    self.dl_forms_written();
                }
                return;
            }
        }
        let m = self.dl_build(&job, HashMap::new(), HashMap::new());
        self.scaled_out = saved_scaled_out;
        let e = m.emitted.clone();
        let unwritten = self.dl_draws_unwritten(&m);
        dl_wait(job, &m, unwritten);
        with(|st| st.memo.insert((e.form, e.index), m));
        EMIT_NS.with(|c| c.set(c.get() + t_emit.elapsed().as_nanos() as u64));
        with_sink(|s| s.emit(e));
        if cap.form {
            self.dl_forms_written();
        }
    }

    /// Whether display list `m` asked what a form reads that pdfTeX has not
    /// written yet (it may have answered as an earlier compile built it).
    fn dl_draws_unwritten(&self, m: &Memo) -> bool {
        m.queries
            .iter()
            .any(|(q, _)| matches!(*q, Query::FormReads(n) if !self.dl_form_written(n)))
    }

    /// Whether pdfTeX has written form `/Fm<form>` (`is_obj_written`): its
    /// list of form objects (`head_tab`, `obj_link`), `obj_info` the form's
    /// `/Fm` number (as `dl_keep_forms_at` reads it).
    fn dl_form_written(&self, form: u32) -> bool {
        let head = (crate::generated::consts::obj_type_xform - 1) as usize;
        let mut k = self.head_tab[head];
        let mut left = self.obj_ptr.max(0) as usize + 1;
        while k > 0 && left > 0 && (k as usize) < self.obj_tab.len() {
            let o = &self.obj_tab[k as usize];
            if o.int0 as u32 == form {
                return o.int2 > -1;
            }
            k = o.int1;
            left -= 1;
        }
        false
    }

    /// pdfTeX wrote a form (it writes the forms a page draws after the
    /// page, a nested form after the form that draws it): the streams that
    /// waited for forms, all of them written now, are built again, and
    /// emitted again where that changed them (spec §6.4).
    fn dl_forms_written(&mut self) {
        // (only what waits for a form: a page waiting for pgf's
        // end-of-document ExtGState was built again at every form pdfTeX
        // wrote after it, +20% compile time for a deck with opacity)
        let waiting: Vec<(bool, u32)> = with(|st| {
            st.waiting
                .iter()
                .filter(|j| j.forms)
                .map(|j| (j.form, j.id))
                .collect()
        })
        .unwrap_or_default();
        let mut ready = Vec::new();
        for key in waiting {
            let Some(m) = with(|st| st.memo.get(&key).cloned()).flatten() else {
                continue;
            };
            let forms = m
                .queries
                .iter()
                .any(|(q, _)| matches!(q, Query::FormReads(_)));
            if forms && !self.dl_draws_unwritten(&m) {
                ready.push(key);
            }
        }
        if ready.is_empty() {
            return;
        }
        let jobs = with(|st| {
            let (now, later): (Vec<Job>, Vec<Job>) = std::mem::take(&mut st.waiting)
                .into_iter()
                .partition(|j| ready.contains(&(j.form, j.id)));
            st.waiting = later;
            now
        })
        .unwrap_or_default();
        for job in jobs {
            self.dl_rebuild(job, false);
        }
    }

    /// Builds `job` again (it waited: `State::waiting`), from the engine's
    /// answers as they were, but for what forms read, asked again, and with
    /// `objs`, the ExtGStates of objects, read again from the objects
    /// (`dl_obj`); emits it again if that changed it.
    fn dl_rebuild(&mut self, job: Job, objs: bool) {
        let Some(old) = with(|st| st.memo.get(&(job.form, job.id)).cloned()).flatten() else {
            return;
        };
        let mut seed = HashMap::new();
        let mut replay = HashMap::new();
        for (q, a) in old.queries.iter() {
            match (q, a) {
                (Query::ExtGState(name), Answer::ExtGState(g)) if objs && g.obj.is_some() => {
                    replay.insert((Replay::ExtGState, name.clone()), g.obj.unwrap());
                }
                (Query::PatternSpace(name), Answer::PatternSpace(a)) if objs && a.obj.is_some() => {
                    replay.insert((Replay::PatternSpace, name.clone()), a.obj.unwrap());
                }
                (Query::Pattern(name), Answer::Pattern(a)) if objs && a.obj.is_some() => {
                    replay.insert((Replay::Pattern, name.clone()), a.obj.unwrap());
                }
                (Query::FormReads(_), _) => {}
                _ => {
                    seed.insert(q.clone(), a.clone());
                }
            }
        }
        let saved_scaled_out = self.scaled_out;
        let m = self.dl_build(&job, seed, replay);
        self.scaled_out = saved_scaled_out;
        let e = m.emitted.clone();
        let same = e.hash == old.emitted.hash && e.body.same(&old.emitted.body);
        let unwritten = self.dl_draws_unwritten(&m);
        dl_wait(job, &m, unwritten);
        with(|st| st.memo.insert((e.form, e.index), m));
        if !same {
            with_sink(|s| s.emit(e));
        }
    }

    /// The display list of `job`, with the engine's answers to the
    /// interpreter: those of `seed`, then the engine's now; an ExtGState
    /// named in `replay` is read from that object (`dl_obj`).
    fn dl_build(
        &mut self,
        job: &Job,
        seed: HashMap<Query, Answer>,
        replay: HashMap<(Replay, Vec<u8>), u32>,
    ) -> Memo {
        let mut frame = job.frame.clone();
        let mut env = Recording {
            env: WidthEnv {
                g: self,
                prefix: job.prefix.clone(),
                form: job.form,
            },
            queries: seed,
            replay,
        };
        let mut out = if job.draft {
            let mut p = Page::new(job.kind, job.id);
            p.flags |= flags::NO_GEOMETRY;
            interp::Output {
                page: p,
                fonts: vec![],
                images: vec![],
                forms: vec![],
                // (no stream: nothing is known of what it reads)
                reads: interp::state::ALL,
                deferred: vec![],
            }
        } else {
            interp::interpret(
                &mut env,
                job.kind,
                job.id,
                &job.bytes,
                job.bh,
                job.ctm,
                &job.markers,
            )
        };
        let mut queries: Vec<(Query, Answer)> = env.queries.into_iter().collect();
        queries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let page = &mut out.page;
        page.flags |= frame.flags & flags::GROUP;
        page.width = job.wsp;
        page.height = job.hsp;
        page.pdf_box = frame.pdf_box;
        page.counts = frame.counts;
        page.flags |= frame.flags & flags::ROTATE_MASK;
        // (a page box the display list cannot tell: `dl_page_boxes`; after
        // the stream's own, whose UNSUPPORTED items number them)
        page.flags |= frame.flags & flags::INCOMPLETE;
        for u in &frame.unsupported {
            if !page.unsupported.contains(u) {
                page.unsupported.push(u.clone());
            }
        }
        debug_assert!(page.links.is_empty() && page.link_borders.is_empty());
        page.links.append(&mut frame.links);
        page.link_borders.append(&mut frame.link_borders);
        page.dests.append(&mut frame.dests);
        // The keys of the fonts and images the items use, then the spans
        // the items and links name.
        let fonts: Vec<(u32, [u8; 32])> = out
            .fonts
            .iter()
            .map(|&f| (f, self.dl_font_key(f)))
            .collect();
        let image_keys: Vec<(u32, Option<[u8; 32]>)> = out
            .images
            .iter()
            .map(|&n| (n, self.dl_image_key(n)))
            .collect();
        let images: Vec<(u32, [u8; 32])> = image_keys
            .iter()
            .filter_map(|&(n, k)| k.map(|k| (n, k)))
            .collect();
        let fk = |f: u16| {
            fonts
                .iter()
                .find(|x| x.0 == f as u32)
                .map_or([0; 32], |x| x.1)
        };
        let ik = |i: u32| images.iter().find(|x| x.0 == i).map_or([0; 32], |x| x.1);
        out.page.hash = out.page.content_hash(&fk, &ik);
        let body = out.page.encode();
        let mut spans: Vec<u32> = Vec::new();
        let mut seen: HashSet<u32> = HashSet::new();
        for s in job
            .markers
            .iter()
            .map(|m| m.span)
            .chain(out.page.links.iter().map(|l| l.span))
        {
            if s != 0 && seen.insert(s) {
                spans.push(s);
            }
        }
        Memo {
            digest: job.digest,
            rotate_inherited: job.rotate_inherited,
            turn: job.frame.flags & flags::ROTATE_MASK,
            queries: Arc::new(queries),
            image_keys: Arc::new(image_keys),
            reads: out.reads,
            deferred: Arc::new(out.deferred),
            emitted: Emitted {
                form: job.form,
                index: job.id,
                body: Arc::new(Body::new(body)),
                hash: out.page.hash,
                fonts,
                images,
                forms: out.forms.clone(),
                spans,
            },
        }
    }

    /// From the form stream's header (changes/displaylist.ch), which prints
    /// the `\pdfxform attr`, token list `p`, then frees it: whether it
    /// makes the form a transparency group (`/Group << /S /Transparency
    /// ... >>`, pgf's `transparency group`), which the FORM's flags say
    /// (spec §4.9: the client composites it, then paints it with the alpha
    /// where it is drawn, as PDF and Core Graphics do).
    pub fn dl_xform_attr(&mut self, p: i32) {
        if !enabled() || p <= 0 {
            return;
        }
        let k = self.pdf_cur_form;
        if k <= 0 || k as usize >= self.obj_tab.len() {
            return;
        }
        let id = self.obj_tab[k as usize].int0 as u32;
        let group = pdfdict::transparency_group(&self.dl_tokens(p));
        with(|st| st.group_form = group.then_some(id));
    }

    /// From `pdf_write_obj` (changes/displaylist.ch): pdfTeX writes raw
    /// object `n` (`\pdfobj`) from string `s`. Its bytes are kept
    /// (`State::objs`), and the streams emitted with an ExtGState of this
    /// object before pdfTeX wrote it are built again from them, and emitted
    /// again where that changed them (spec §6.4: a page that arrives again
    /// replaces the earlier one). pgf writes its ExtGState dictionary at
    /// the end of the document, after the pages that use it.
    pub fn dl_obj(&mut self, n: i32, s: i32) {
        self.note_raw_object();
        if !enabled() || n <= 0 || n as usize >= self.obj_tab.len() {
            return;
        }
        let data = self.obj_tab[n as usize].int4;
        let at = |k: i32| self.pdf_mem.get((data + k) as usize).copied().unwrap_or(1);
        if at(3) > 0 {
            // a file's contents: not the bytes of an earlier run
            with(|st| {
                st.objs.remove(&(n as u32));
                st.streams.remove(&(n as u32));
            });
            return;
        }
        if at(1) > 0 {
            // a stream: its attributes are still a token list here
            // (`obj_obj_stream_attr`, deleted once written)
            let attr = match at(2) {
                0 => Vec::new(),
                t => self.dl_tokens(t),
            };
            let bytes = Arc::new(self.str_bytes(s));
            with(|st| {
                st.objs.remove(&(n as u32));
                st.streams.insert(n as u32, (Arc::new(attr), bytes))
            });
            return;
        }
        let bytes = Arc::new(self.str_bytes(s));
        let hash = crate::persist::hash128(&bytes);
        let n = n as u32;
        // (the pages shipped in this run or kept by the checkpoint it
        // resumed from; a later one is shipped again, or no longer exists)
        let pages = self.total_pages.max(0) as u32;
        let jobs = with(|st| {
            // (a stream an earlier run wrote as this object is not it now)
            st.streams.remove(&n);
            st.objs.insert(n, bytes);
            // Built again: what read this object before pdfTeX wrote it in
            // this run, or from bytes other than these (a page kept from an
            // earlier run, with the object written again otherwise).
            // (a job whose stream was emitted since from other bytes is
            // dropped: `dl_wait` would have replaced it, but for a stream of
            // an earlier job)
            let memo = &st.memo;
            st.waiting.retain(|j| {
                memo.get(&(j.form, j.id))
                    .is_some_and(|m| m.digest == j.digest)
            });
            let (now, later): (Vec<Job>, Vec<Job>) =
                std::mem::take(&mut st.waiting).into_iter().partition(|j| {
                    (j.form || j.id < pages)
                        && memo
                            .get(&(j.form, j.id))
                            .is_some_and(|m| m.queries.iter().any(|(_, a)| a.stale(n, hash)))
                });
            st.waiting = later;
            st.writing = Some(n);
            now
        })
        .unwrap_or_default();
        for job in jobs {
            self.dl_rebuild(job, true);
        }
        with(|st| st.writing = None);
    }

    /// Whether a memo's display list is the one the engine would build now
    /// from the same stream (its `digest` matched): the engine still gives
    /// the interpreter the same answers, and the fonts and images it names
    /// still have the same keys.
    fn dl_memo_holds(&mut self, m: &Memo, prefix: &[u8]) -> bool {
        let mut env = WidthEnv {
            g: self,
            prefix: prefix.to_vec(),
            form: m.emitted.form,
        };
        let same = m.queries.iter().all(|(q, a)| q.clone().ask(&mut env) == *a);
        same && m
            .emitted
            .fonts
            .iter()
            .all(|&(f, k)| self.dl_font_key(f) == k)
            && m.image_keys.iter().all(|&(n, k)| self.dl_image_key(n) == k)
    }

    /// `pdf_print_bp(s)`'s number, exactly.
    fn dl_bp(&mut self, s: i32) -> Fx {
        let d = self.fixed_decimal_digits;
        let v = self.divide_scaled(s, self.one_hundred_bp, d + 2);
        Fx(v as i128 * 10i128.pow((12 - d) as u32))
    }

    /// `pdf_print_mag_bp(s)`'s number.
    fn dl_mag_bp(&mut self, s: i32, mag: i32) -> Fx {
        let s = if mag != 1000 {
            self.round_xn_over_d(s, mag, 1000)
        } else {
            s
        };
        self.dl_bp(s)
    }
}

/// A PK font's Type 3 description ([`Globals::dl_type3`]).
struct Type3 {
    matrix: String,
    dpi: u32,
    /// The PK file's path and its bitmap program.
    program: Option<(String, Vec<u8>)>,
}

/// `pdf_print_real(m, d)`'s text: `m / 10^d`, without trailing zeros.
fn format_real(m: i32, d: u32) -> String {
    let neg = m < 0;
    let m = (m as i64).abs();
    let p = 10i64.pow(d);
    let mut s = String::new();
    if neg {
        s.push('-');
    }
    s.push_str(&(m / p).to_string());
    let frac = m % p;
    if frac > 0 {
        let digits = format!("{frac:0width$}", width = d as usize);
        s.push('.');
        s.push_str(digits.trim_end_matches('0'));
    }
    s
}

/// `interp::Output::deferred`, shared.
type Deferred = Arc<Vec<(u32, u32)>>;

/// A display list as `dl_emit` built it (`State::memo`).
#[derive(Clone)]
struct Memo {
    /// The stream's bytes and markers, its index and box, the counts and
    /// links (`dl_emit`).
    digest: [u64; 4],
    /// Every question the interpreter asked the engine, with its answer.
    queries: Arc<Vec<(Query, Answer)>>,
    /// The images the items name, with their keys as `dl_image_key` gave them.
    image_keys: Arc<Vec<(u32, Option<[u8; 32]>)>>,
    /// Of a form: what it reads of the state where it is drawn
    /// (`interp::Output::reads`).
    reads: u32,
    /// Of a form: the forms it drew before they were known
    /// (`interp::Output::deferred`).
    deferred: Deferred,
    /// Of a page: it has no `/Rotate` of its own, so it shows the one of
    /// the root `/Pages` node, which pdfTeX writes from `\pdfpagesattr` at
    /// the end of the document (`Globals::dl_pages_tree`).
    rotate_inherited: bool,
    /// Of a page: the turn its body carries (`flags::ROTATE_MASK`), here so
    /// that `dl_pages_tree` need not unpack every page to read it.
    turn: u32,
    emitted: Emitted,
}

/// A question the interpreter asks the engine (`interp::Env`).
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Query {
    Width(u32, u8),
    Advance(u32, u8),
    FontProblem(u32),
    Typeset(u32, u8),
    /// A shading of the stream's resources, by name: the resources are not
    /// in the memo's digest (pgf's shadings are forms with the same `/Sh
    /// sh` stream and different resources).
    Shading(Vec<u8>),
    FormReads(u32),
    ImageIsPdfPage(u32),
    /// An ExtGState of the stream's resources, by name (`gs`).
    ExtGState(Vec<u8>),
    /// The form a soft mask's group object is (`gs`).
    SoftMaskForm(u32),
    /// Whether image `/Im<n>` is a PDF page with a transparency group.
    ImageGroup(u32),
    /// What image `/Im<n>`, an included PDF page, reads where it is drawn.
    ImageReads(u32),
    /// A colour space of the stream's resources, by name (`cs`): a pattern
    /// space's base.
    PatternSpace(Vec<u8>),
    /// A pattern of the stream's resources, by name (`scn`).
    Pattern(Vec<u8>),
}

/// A `\pdfobj stream` as `dl_obj` keeps it: its attributes and its data.
type ObjStream = (Arc<Vec<u8>>, Arc<Vec<u8>>);

/// What a replayed answer was read from (`Recording::replay`).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Replay {
    ExtGState,
    PatternSpace,
    Pattern,
}

/// The engine's answer to a question about a resource the stream's
/// resources may name by reference (`Query::PatternSpace`,
/// `Query::Pattern`): pgf writes its `/ColorSpace` and `/Pattern`
/// dictionaries at the end of the document, after the pages.
#[derive(Clone, PartialEq)]
struct ObjAnswer<T> {
    /// The object the resources name for the dictionary, if by reference,
    /// and a hash of the bytes it was read from, if the engine has them.
    obj: Option<u32>,
    hash: Option<[u64; 2]>,
    /// pdfTeX has written that object in this run.
    written: bool,
    value: T,
}

/// The engine's answer to `Query::ExtGState`.
#[derive(Clone, PartialEq)]
struct GsAnswer {
    /// The object the resources name for their ExtGStates (`/ExtGState n
    /// 0 R`), if they name one, and a hash of the bytes it was read from,
    /// if the engine has them.
    obj: Option<u32>,
    hash: Option<[u64; 2]>,
    /// pdfTeX has written that object in this run.
    written: bool,
    gs: Result<interp::ExtG, String>,
}

#[derive(Clone, PartialEq)]
enum Answer {
    Width(Option<i64>),
    Advance(Option<(i64, i64)>),
    FontProblem(Option<String>),
    Typeset(bool),
    Shading(Option<Vec<u8>>),
    FormReads(Option<u32>),
    ImageIsPdfPage(bool),
    ExtGState(GsAnswer),
    SoftMaskForm(Result<u32, String>),
    ImageGroup(Option<bool>),
    ImageReads(u32),
    PatternSpace(ObjAnswer<Option<u8>>),
    Pattern(ObjAnswer<Result<Arc<interp::Pattern>, String>>),
}

impl Answer {
    /// The object the answer was read from, if one.
    fn obj(&self) -> Option<u32> {
        match self {
            Answer::ExtGState(g) => g.obj,
            Answer::PatternSpace(a) => a.obj,
            Answer::Pattern(a) => a.obj,
            _ => None,
        }
    }
    /// Read from object `n` before pdfTeX wrote it in this run, or from
    /// bytes other than those whose hash is `hash` (a stream kept from an
    /// earlier run, with the object written again otherwise).
    fn stale(&self, n: u32, hash: [u64; 2]) -> bool {
        let (obj, written, h) = match self {
            Answer::ExtGState(g) => (g.obj, g.written, g.hash),
            Answer::PatternSpace(a) => (a.obj, a.written, a.hash),
            Answer::Pattern(a) => (a.obj, a.written, a.hash),
            _ => return false,
        };
        obj == Some(n) && (!written || h != Some(hash))
    }
}

impl Query {
    fn ask(self, env: &mut WidthEnv<'_>) -> Answer {
        use interp::Env;
        match self {
            Query::Width(f, c) => Answer::Width(env.width(f, c)),
            Query::Advance(f, c) => Answer::Advance(env.advance(f, c)),
            Query::FontProblem(f) => Answer::FontProblem(env.font_problem(f)),
            Query::Typeset(f, c) => Answer::Typeset(env.typeset(f, c)),
            Query::Shading(name) => Answer::Shading(env.shading(&name)),
            Query::FormReads(n) => Answer::FormReads(env.form_reads(n)),
            Query::ImageIsPdfPage(n) => Answer::ImageIsPdfPage(env.image_is_pdf_page(n)),
            Query::ExtGState(name) => Answer::ExtGState(env.ext_gstate_answer(&name)),
            Query::SoftMaskForm(n) => Answer::SoftMaskForm(env.soft_mask_form(n)),
            Query::ImageGroup(n) => Answer::ImageGroup(env.image_group(n)),
            Query::ImageReads(n) => Answer::ImageReads(env.image_reads(n)),
            Query::PatternSpace(name) => {
                Answer::PatternSpace(env.pattern_space_answer(&name, None))
            }
            Query::Pattern(name) => Answer::Pattern(env.pattern_answer(&name, None)),
        }
    }
}

/// The engine's answers to the interpreter, noted (`Memo::queries`).
struct Recording<'a> {
    env: WidthEnv<'a>,
    queries: HashMap<Query, Answer>,
    /// ExtGStates (and pattern spaces, patterns) read from these objects,
    /// not from the resources now (`Globals::dl_obj`).
    replay: HashMap<(Replay, Vec<u8>), u32>,
}

impl interp::Env for Recording<'_> {
    fn width(&mut self, font: u32, code: u8) -> Option<i64> {
        let q = Query::Width(font, code);
        if let Some(Answer::Width(a)) = self.queries.get(&q) {
            return *a;
        }
        let a = self.env.width(font, code);
        self.queries.insert(q, Answer::Width(a));
        a
    }
    fn advance(&mut self, font: u32, code: u8) -> Option<(i64, i64)> {
        let q = Query::Advance(font, code);
        if let Some(Answer::Advance(a)) = self.queries.get(&q) {
            return *a;
        }
        let a = self.env.advance(font, code);
        self.queries.insert(q, Answer::Advance(a));
        a
    }
    fn font_problem(&mut self, font: u32) -> Option<String> {
        let q = Query::FontProblem(font);
        if let Some(Answer::FontProblem(a)) = self.queries.get(&q) {
            return a.clone();
        }
        let a = self.env.font_problem(font);
        self.queries.insert(q, Answer::FontProblem(a.clone()));
        a
    }
    fn typeset(&mut self, font: u32, code: u8) -> bool {
        let q = Query::Typeset(font, code);
        if let Some(Answer::Typeset(a)) = self.queries.get(&q) {
            return *a;
        }
        let a = self.env.typeset(font, code);
        self.queries.insert(q, Answer::Typeset(a));
        a
    }
    fn image_is_pdf_page(&mut self, image: u32) -> bool {
        let q = Query::ImageIsPdfPage(image);
        if let Some(Answer::ImageIsPdfPage(a)) = self.queries.get(&q) {
            return *a;
        }
        let a = self.env.image_is_pdf_page(image);
        self.queries.insert(q, Answer::ImageIsPdfPage(a));
        a
    }
    fn resname_prefix(&self) -> &[u8] {
        self.env.resname_prefix()
    }
    fn shading(&mut self, name: &[u8]) -> Option<Vec<u8>> {
        let q = Query::Shading(name.to_vec());
        if let Some(Answer::Shading(a)) = self.queries.get(&q) {
            return a.clone();
        }
        let a = self.env.shading(name);
        self.queries.insert(q, Answer::Shading(a.clone()));
        a
    }
    fn form_reads(&mut self, form: u32) -> Option<u32> {
        let q = Query::FormReads(form);
        if let Some(Answer::FormReads(a)) = self.queries.get(&q) {
            return *a;
        }
        let a = self.env.form_reads(form);
        self.queries.insert(q, Answer::FormReads(a));
        a
    }
    fn ext_gstate(&mut self, name: &[u8]) -> Result<interp::ExtG, String> {
        let q = Query::ExtGState(name.to_vec());
        if let Some(Answer::ExtGState(a)) = self.queries.get(&q) {
            return a.gs.clone();
        }
        let a = match self.replay.get(&(Replay::ExtGState, name.to_vec())) {
            Some(&n) => self.env.ext_gstate_obj(n, name),
            None => self.env.ext_gstate_answer(name),
        };
        let gs = a.gs.clone();
        self.queries.insert(q, Answer::ExtGState(a));
        gs
    }
    fn soft_mask_form(&mut self, obj: u32) -> Result<u32, String> {
        let q = Query::SoftMaskForm(obj);
        if let Some(Answer::SoftMaskForm(a)) = self.queries.get(&q) {
            return a.clone();
        }
        let a = self.env.soft_mask_form(obj);
        self.queries.insert(q, Answer::SoftMaskForm(a.clone()));
        a
    }
    fn image_group(&mut self, image: u32) -> Option<bool> {
        let q = Query::ImageGroup(image);
        if let Some(Answer::ImageGroup(a)) = self.queries.get(&q) {
            return *a;
        }
        let a = self.env.image_group(image);
        self.queries.insert(q, Answer::ImageGroup(a));
        a
    }
    fn pattern_space(&mut self, name: &[u8]) -> Option<u8> {
        let q = Query::PatternSpace(name.to_vec());
        if let Some(Answer::PatternSpace(a)) = self.queries.get(&q) {
            return a.value;
        }
        let obj = self
            .replay
            .get(&(Replay::PatternSpace, name.to_vec()))
            .copied();
        let a = self.env.pattern_space_answer(name, obj);
        let v = a.value;
        self.queries.insert(q, Answer::PatternSpace(a));
        v
    }
    fn pattern(&mut self, name: &[u8]) -> Result<Arc<interp::Pattern>, String> {
        let q = Query::Pattern(name.to_vec());
        if let Some(Answer::Pattern(a)) = self.queries.get(&q) {
            return a.value.clone();
        }
        let obj = self.replay.get(&(Replay::Pattern, name.to_vec())).copied();
        let a = self.env.pattern_answer(name, obj);
        let v = a.value.clone();
        self.queries.insert(q, Answer::Pattern(a));
        v
    }
    fn image_reads(&mut self, image: u32) -> u32 {
        let q = Query::ImageReads(image);
        if let Some(Answer::ImageReads(a)) = self.queries.get(&q) {
            return *a;
        }
        let a = self.env.image_reads(image);
        self.queries.insert(q, Answer::ImageReads(a));
        a
    }
}

struct WidthEnv<'a> {
    g: &'a mut Globals,
    prefix: Vec<u8>,
    /// The stream is a form's (`pdf_cur_form`), not a page's.
    form: bool,
}

impl WidthEnv<'_> {
    /// The stream's resources as pdfTeX writes them: the form's
    /// (`\pdfxform resources`) or the page's (`\pdfpageresources`).
    fn resources(&mut self) -> Option<Vec<u8>> {
        let g = &mut *self.g;
        let toks = if self.form {
            let k = g.pdf_cur_form;
            if k <= 0 || k as usize >= g.obj_tab.len() {
                return None;
            }
            let data = g.obj_tab[k as usize].int4;
            *g.pdf_mem.get((data + 5) as usize)?
        } else {
            g.eqtb[PDF_PAGE_RESOURCES_LOC - 1].hh().rh()
        };
        if toks == 0 {
            return None;
        }
        Some(g.dl_tokens(toks))
    }

    /// ExtGState `/<name>` of the stream's resources.
    fn ext_gstate_answer(&mut self, name: &[u8]) -> GsAnswer {
        let res = self.resources().unwrap_or_default();
        match pdfdict::ext_gstates(&res) {
            Some(pdfdict::ExtGStates::Direct(r)) => GsAnswer {
                obj: None,
                hash: None,
                written: true,
                gs: pdfdict::ext_gstate(&res[r], name),
            },
            Some(pdfdict::ExtGStates::Ref(n)) => self.ext_gstate_obj(n, name),
            None => GsAnswer {
                obj: None,
                hash: None,
                written: true,
                gs: Err("gs".into()),
            },
        }
    }

    /// The dictionary the stream's resources give for `key` (`ColorSpace`,
    /// `Pattern`): its bytes, and the object it is, if by reference
    /// (`replay`: that object, whatever the resources now say), with
    /// whether pdfTeX has written it in this run (as an [`ObjAnswer`]).
    fn res_dict(&mut self, key: &[u8], replay: Option<u32>) -> ObjAnswer<Option<Vec<u8>>> {
        let direct = |value| ObjAnswer {
            obj: None,
            hash: None,
            written: true,
            value,
        };
        let at = match replay {
            Some(n) => Some(pdfdict::Entry::Ref(n)),
            None => {
                let res = self.resources().unwrap_or_default();
                match pdfdict::entry(&res, key) {
                    Some(pdfdict::Entry::Direct(r)) => return direct(Some(res[r].to_vec())),
                    e => e,
                }
            }
        };
        match at {
            Some(pdfdict::Entry::Ref(n)) => {
                let (written, b) = self.obj_bytes(n);
                ObjAnswer {
                    obj: Some(n),
                    hash: b.as_ref().map(|b| crate::persist::hash128(b)),
                    written,
                    value: b.map(|b| b.to_vec()),
                }
            }
            _ => direct(None),
        }
    }

    /// Object `n`'s bytes as pdfTeX wrote it last (`dl_obj`), and whether
    /// it has written it in this run.
    fn obj_bytes(&mut self, n: u32) -> (bool, Option<Arc<Vec<u8>>>) {
        let g = &*self.g;
        let written = with(|st| st.writing == Some(n)).unwrap_or(false)
            || g.obj_tab.get(n as usize).is_some_and(|o| o.int2 > -1);
        (written, with(|st| st.objs.get(&n).cloned()).flatten())
    }

    /// Colour space `/<name>` of the stream's resources as a pattern space
    /// (`interp::Env::pattern_space`).
    fn pattern_space_answer(&mut self, name: &[u8], replay: Option<u32>) -> ObjAnswer<Option<u8>> {
        let ObjAnswer {
            obj,
            hash,
            written,
            value: dict,
        } = self.res_dict(b"ColorSpace", replay);
        ObjAnswer {
            obj,
            hash,
            written,
            value: dict.and_then(|d| pdfdict::pattern_space(&d, name)),
        }
    }

    /// Pattern `/<name>` of the stream's resources (`interp::Env::pattern`):
    /// the dictionary names a `\pdfobj stream` pdfTeX has written (pgf
    /// writes each pattern `\immediate`ly), kept by `dl_obj`, or a
    /// `\pdfobj` shading pattern naming such a stream of a mesh shading
    /// (pgfplots' `shader=interp`, spec §4.11).
    fn pattern_answer(
        &mut self,
        name: &[u8],
        replay: Option<u32>,
    ) -> ObjAnswer<Result<Arc<interp::Pattern>, String>> {
        let ObjAnswer {
            obj,
            hash,
            written,
            value: dict,
        } = self.res_dict(b"Pattern", replay);
        let value = (|| {
            let m = pdfdict::pattern_ref(&dict?, name)?;
            if let Some((attr, data)) = with(|st| st.streams.get(&m).cloned()).flatten() {
                return pdfdict::tiling_pattern(&attr).then(|| {
                    let mut d = b"<<".to_vec();
                    d.extend_from_slice(&attr);
                    d.extend_from_slice(b">>");
                    Arc::new(interp::Pattern {
                        dict: d,
                        content: data.to_vec(),
                    })
                });
            }
            let pat = with(|st| st.objs.get(&m).cloned()).flatten()?;
            let (mx, k) = pdfdict::shading_pattern(&pat)?;
            let (attr, data) = with(|st| st.streams.get(&k).cloned()).flatten()?;
            pdfdict::mesh_shading(&attr).then(|| Arc::new(shading_pattern(mx, &attr, &data)))
        })()
        .ok_or_else(|| "fill colour space".to_string());
        ObjAnswer {
            obj,
            hash,
            written,
            value,
        }
    }

    /// ExtGState `/<name>` of object `n`, as pdfTeX wrote it last (in this
    /// run, or else in an earlier one, until it writes it again).
    fn ext_gstate_obj(&mut self, n: u32, name: &[u8]) -> GsAnswer {
        let g = &*self.g;
        let written = with(|st| st.writing == Some(n)).unwrap_or(false)
            || g.obj_tab.get(n as usize).is_some_and(|o| o.int2 > -1);
        match with(|st| st.objs.get(&n).cloned()).flatten() {
            Some(b) => GsAnswer {
                obj: Some(n),
                hash: Some(crate::persist::hash128(&b)),
                written,
                gs: pdfdict::ext_gstate(&b, name),
            },
            None => GsAnswer {
                obj: Some(n),
                hash: None,
                written,
                gs: Err("gs".into()),
            },
        }
    }
}

impl interp::Env for WidthEnv<'_> {
    fn width(&mut self, font: u32, code: u8) -> Option<i64> {
        let g = &mut *self.g;
        if let Some(t) = with(|st| {
            st.widths
                .get(&font)
                .map(|t| t.as_ref().map(|w| w[code as usize]))
        })
        .flatten()
        {
            return t;
        }
        if font == 0 || font as i32 > g.font_ptr {
            return None;
        }
        // writefont.c's /Widths: divide_scaled(get_charwidth(f, i),
        // pdf_font_size[f], 4) tenths, f the font that owns /F<font>.
        let f = font as i32;
        let size = g.pdf_font_size[f as usize];
        let table = (size != 0).then(|| {
            let mut t = Box::new([0i64; 256]);
            for c in 0..256 {
                let w = g.get_charwidth(f, c);
                t[c as usize] = g.divide_scaled(w, size, 4) as i64;
            }
            t
        });
        let w = table.as_ref().map(|t| t[code as usize]);
        with(|st| st.widths.insert(font, table));
        w
    }
    fn advance(&mut self, font: u32, code: u8) -> Option<(i64, i64)> {
        let g = &mut *self.g;
        if font == 0 || font as i32 > g.font_ptr {
            return None;
        }
        let f = font as i32;
        match g.dl_font_kind(f) {
            FontKind::Mapped => self.width(font, code).map(|w| (w, 10_000)),
            // (a .pgc font's widths and /FontMatrix are its file's)
            FontKind::Pgc => None,
            FontKind::Pk => {
                if let Some(t) = with(|st| {
                    st.advances
                        .get(&font)
                        .map(|t| t.as_ref().map(|(w, d)| (w[code as usize], *d)))
                })
                .flatten()
                {
                    return t;
                }
                // writet3.c: /Widths entry i is pdfprintreal(pk_char_width(f,
                // w_i), 2), /FontMatrix pdfprintreal(pk_font_scale, 5): the
                // advance per unit size is w_i/100 * s/10^5.
                let saved = g.scaled_out;
                let s = g.get_pk_font_scale(f) as i64;
                let mut t = Box::new([0i64; 256]);
                for c in 0..256 {
                    let w = g.get_charwidth(f, c);
                    t[c as usize] = g.pk_char_width(f, w) as i64 * s;
                }
                g.scaled_out = saved;
                let r = Some((t[code as usize], 10_000_000));
                with(|st| st.advances.insert(font, Some((t, 10_000_000))));
                r
            }
        }
    }
    fn font_problem(&mut self, font: u32) -> Option<String> {
        let key = self.g.dl_font_key(font);
        with(|st| st.fonts.get(&key).and_then(|f| f.problem.clone())).flatten()
    }
    fn typeset(&mut self, font: u32, code: u8) -> bool {
        // pdfTeX marks a character on the font that typeset it; a font
        // sharing another's PDF object (`pdf_font_num` < 0) has its marks
        // merged into that font's only when the fonts are written (§801).
        let g = &mut *self.g;
        let f = font as i32;
        if f <= 0 || f > g.font_ptr {
            return true;
        }
        if g.ask_used_char(f, code as i32) {
            return true;
        }
        (1..=g.font_ptr)
            .any(|k| g.pdf_font_num[k as usize] == -f && g.ask_used_char(k, code as i32))
    }
    fn image_is_pdf_page(&mut self, image: u32) -> bool {
        // By the IMAGE the display list names it with (`dl_image_info`).
        let Some(key) = self.g.dl_image_key(image) else {
            return false;
        };
        with(|st| {
            st.images
                .get(&key)
                .is_some_and(|i| i.str_field("type") == Some("pdf"))
        })
        .unwrap_or(false)
    }
    fn resname_prefix(&self) -> &[u8] {
        &self.prefix
    }
    /// What image `/Im<image>` reads of the state it is drawn in
    /// (`Globals::dl_image_reads`): an included PDF page what its content
    /// paints with before it sets it, a raster image nothing.
    fn image_reads(&mut self, image: u32) -> u32 {
        self.g.dl_image_reads(image)
    }
    /// From the stream's resources as pdfTeX will write them after it
    /// (`@<Print additional resources@>`): the form's `\pdfxform resources`
    /// (`obj_xform_resources`) or the page's `\pdfpageresources`.
    fn shading(&mut self, name: &[u8]) -> Option<Vec<u8>> {
        pdfdict::shading(&self.resources()?, name)
    }
    fn pattern_space(&mut self, name: &[u8]) -> Option<u8> {
        self.pattern_space_answer(name, None).value
    }
    fn pattern(&mut self, name: &[u8]) -> Result<Arc<interp::Pattern>, String> {
        self.pattern_answer(name, None).value
    }
    fn ext_gstate(&mut self, name: &[u8]) -> Result<interp::ExtG, String> {
        self.ext_gstate_answer(name).gs
    }
    /// The form XObject that is object `obj`: its `/Fm` number (`obj_info`
    /// in pdfTeX's list of forms), once pdfTeX has written it.
    fn soft_mask_form(&mut self, obj: u32) -> Result<u32, String> {
        let g = &*self.g;
        let head = (crate::generated::consts::obj_type_xform - 1) as usize;
        let mut k = g.head_tab[head];
        let mut left = g.obj_ptr.max(0) as usize + 1;
        while k > 0 && left > 0 && (k as usize) < g.obj_tab.len() {
            let o = &g.obj_tab[k as usize];
            if k as u32 == obj {
                return if o.int2 > -1 {
                    Ok(o.int0 as u32)
                } else {
                    Err("gs /SMask (a group not written yet)".into())
                };
            }
            k = o.int1;
            left -= 1;
        }
        Err("gs /SMask (a group that is not a form)".into())
    }
    /// From the image's description (protocol §5.2): a PDF's `group`.
    fn image_group(&mut self, image: u32) -> Option<bool> {
        let key = self.g.dl_image_key(image)?;
        with(|st| {
            let info = st.images.get(&key)?;
            (info.str_field("type") == Some("pdf"))
                .then(|| matches!(info.get("group"), Some(Json::Bool(true))))
        })
        .flatten()
    }
    /// What form `/Fm<form>` reads (`interp::Output::reads`), from the
    /// display lists emitted for it and the forms it draws
    /// (`written_form_reads`); unknown when none was.
    fn form_reads(&mut self, form: u32) -> Option<u32> {
        self.form_reads_at(form, 0)
    }
}

impl WidthEnv<'_> {
    /// [`interp::Env::form_reads`], `depth` forms down: a form's own reads,
    /// and what the forms it drew before they were known read of what they
    /// inherited there.
    fn form_reads_at(&mut self, form: u32, depth: u32) -> Option<u32> {
        if depth >= 8 {
            return None;
        }
        let (reads, deferred) = self.written_form_reads(form)?;
        let mut all = reads;
        for &(n, inherited) in deferred.iter() {
            all |= self.form_reads_at(n, depth + 1)? & inherited;
        }
        Some(all)
    }

    /// What form `form` reads itself, and what it drew before it was known:
    /// from the display list emitted for it, in this run once pdfTeX has
    /// written it; before that, as an earlier compile built it, if one did
    /// (the stream that asks waits for the form and is built again when it
    /// is written: `dl_wait`, `dl_forms_written`).
    fn written_form_reads(&mut self, form: u32) -> Option<(u32, Deferred)> {
        // (a form the preamble of a persisted S₀ wrote: as S₀ kept it, in a
        // process that opened S₀ and never builds it; fuzz lane fuzz-3, a
        // beamer theme's shadow drawn as no soft mask after a reopen)
        with(|st| {
            st.memo
                .get(&(true, form))
                .map(|m| (m.reads, m.deferred.clone()))
                .or_else(|| st.kept_reads.get(&form).cloned())
        })
        .flatten()
    }
}

// ---------------------------------------------------------------------------
// links and destinations

impl Globals {
    fn m_rh(&self, p: i32) -> i32 {
        self.mem[p as usize].hh().rh()
    }
    fn m_lh(&self, p: i32) -> i32 {
        self.mem[p as usize].hh().lh()
    }
    fn m_b0(&self, p: i32) -> i32 {
        self.mem[p as usize].hh().b0()
    }
    fn m_b1(&self, p: i32) -> i32 {
        self.mem[p as usize].hh().b1()
    }
    fn m_int(&self, p: i32) -> i32 {
        self.mem[p as usize].int()
    }

    /// `tokens_to_string(p)`'s bytes, with the string pool as it was.
    fn dl_tokens(&mut self, p: i32) -> Vec<u8> {
        if p == 0 {
            return Vec::new();
        }
        let saved_last = self.last_tokens_string;
        let s = self.tokens_to_string(p);
        let b = self.str_bytes(s);
        self.flush_str(s);
        self.last_tokens_string = saved_last;
        b
    }

    /// The page's MediaBox and `/Rotate` as the PDF gives them (#2473).
    /// pdfTeX writes `\pdfpageattr` into the page object as it is, after a
    /// `/MediaBox [0 0 w h]` of its own unless the text contains `/MediaBox`
    /// anywhere (`substr_of_str`: in a string, a comment, a nested
    /// dictionary or a longer name too, which then leaves the page with no
    /// MediaBox of its own); and `\pdfpagesattr` into the root `/Pages`
    /// node, at the end of the document, which a page without its own
    /// `/Rotate` takes it from (here as it is now; `dl_pages_tree` sends
    /// again each page the end of the document turns otherwise). Of repeated
    /// keys the last counts; a `/Rotate` that is not an integer does not
    /// count (pdflscape adds `/Rotate 90` to `\pdfpageattr` for a
    /// landscape page). A CropBox is not told: the client shows the
    /// MediaBox, as its PDF reference does.
    fn dl_page_boxes(&mut self, bw: Fx, bh: Fx) -> PageBoxes {
        let own = self.dl_tokens(self.eqtb[PAGE_ATTR_LOC - 1].hh().rh());
        let given = own.windows(9).any(|w| w == b"/MediaBox");
        let mut b = PageBoxes {
            media: (!given).then_some([Fx::ZERO, Fx::ZERO, bw, bh]),
            rotate: 0,
            rotate_inherited: true,
            problem: None,
        };
        match pdfdict::page_entries(&own, b"MediaBox") {
            // (a MediaBox pdfTeX wrote too, `/Media#42ox`: the last counts)
            Some(m) if !m.is_empty() => {
                b.media = pdfdict::rect(m[m.len() - 1]).and_then(page_box);
            }
            // none of its own: from the `/Pages` node, as pdfTeX writes it
            // at the end of the document (not told), or none at all
            Some(_) => {}
            None => b.problem = Some("page attributes"),
        }
        match last_rotate(&own) {
            Some(r) => {
                b.rotate = r;
                b.rotate_inherited = false;
            }
            None => {
                let pages = self.dl_tokens(self.eqtb[PAGES_ATTR_LOC - 1].hh().rh());
                b.rotate = last_rotate(&pages).unwrap_or(0);
            }
        }
        b
    }

    /// The end of the document, as pdfTeX writes the `/Pages` tree
    /// (changes/displaylist.ch): the root node gets `\pdfpagesattr` as it is
    /// now, so every page without a `/Rotate` of its own shows this one. A
    /// page shipped (in this run, or kept from the run a checkpoint was
    /// taken in) with another is sent again, turned as the PDF turns it;
    /// the flags are not in the content hash (spec §4.7), so only they
    /// change.
    pub fn dl_pages_tree(&mut self) {
        if !enabled() {
            return;
        }
        let pages = self.dl_tokens(self.eqtb[PAGES_ATTR_LOC - 1].hh().rh());
        let want = flags::rotate(last_rotate(&pages).unwrap_or(0));
        let n = self.total_pages.max(0) as u32;
        let again: Vec<Emitted> = with(|st| {
            let mut again = Vec::new();
            // (a page still waiting is built again from its frame, below;
            // what the memo holds of it is older)
            let waiting: HashSet<u32> = st
                .waiting
                .iter()
                .filter(|j| !j.form)
                .map(|j| j.id)
                .collect();
            for i in 0..n {
                let Some(m) = st.memo.get_mut(&(false, i)) else {
                    continue;
                };
                if !m.rotate_inherited || m.turn == want || waiting.contains(&i) {
                    continue;
                }
                // (unpacked, if the host packed it, only where it turns)
                let plain = m.emitted.body.bytes();
                let Some(f) = plain.get(4..8) else {
                    continue;
                };
                let had = u32::from_le_bytes([f[0], f[1], f[2], f[3]]);
                m.turn = want;
                let mut body = plain.to_vec();
                let now = (had & !flags::ROTATE_MASK) | want;
                body[4..8].copy_from_slice(&now.to_le_bytes());
                m.emitted.body = Arc::new(Body::new(body));
                again.push(m.emitted.clone());
            }
            for j in st
                .waiting
                .iter_mut()
                .filter(|j| !j.form && j.rotate_inherited)
            {
                j.frame.flags = (j.frame.flags & !flags::ROTATE_MASK) | want;
            }
            again
        })
        .unwrap_or_default();
        for e in again {
            with_sink(|s| s.emit(e));
        }
    }

    fn dl_links(&mut self, page: &mut Page, mag: i32) {
        let scale = |v: i32, g: &mut Globals| {
            if mag != 1000 {
                g.round_xn_over_d(v, mag, 1000)
            } else {
                v
            }
        };
        // `\pdfannot`s that are link annotations (`/Subtype /Link`), first,
        // as the page's `/Annots` lists them (§771): a raw action whose
        // data is the annotation's dictionary as pdfTeX writes it (§781),
        // its rectangle the node's, with no margin (`do_annot`) (#2589).
        // Each link's border (`LINK_BORDERS`): from the annotation's own
        // dictionary, as pdfTeX writes it (§771-772).
        let mut borders: Vec<LinkBorder> = Vec::new();
        let mut k = self.pdf_annot_list;
        let mut guard = 0;
        while k != 0 && guard < 1_000_000 {
            guard += 1;
            let objnum = self.m_lh(k);
            let i = self.obj_tab[objnum as usize].int4; // obj_annot_ptr
            let data = self.dl_tokens(self.m_lh(i + 5)); // pdf_annot_data
            if pdfdict::is_link_annot(&data) {
                borders.push(LinkBorder::of_annot(&data));
                let rect = [
                    scale(self.m_int(i + 1), self),
                    scale(self.m_int(i + 2), self),
                    scale(self.m_int(i + 3), self),
                    scale(self.m_int(i + 4), self),
                ];
                let (kind, data) = match uri_of(&data) {
                    Some(u) => (LinkKind::Uri, u),
                    None => (LinkKind::Raw, data),
                };
                page.links.push(Link {
                    rect,
                    span: loc_span(self.side_get(i)),
                    kind,
                    file: Vec::new(),
                    data,
                });
            }
            k = self.m_rh(k);
        }
        let mut k = self.pdf_link_list;
        guard = 0;
        while k != 0 && guard < 1_000_000 {
            guard += 1;
            let objnum = self.m_lh(k);
            let i = self.obj_tab[objnum as usize].int4; // obj_annot_ptr
            let rect = [
                scale(self.m_int(i + 1), self),
                scale(self.m_int(i + 2), self),
                scale(self.m_int(i + 3), self),
                scale(self.m_int(i + 4), self),
            ];
            let a = self.m_rh(i + 5); // pdf_link_action
            let attr = self.dl_tokens(self.m_lh(i + 5)); // pdf_link_attr
            let span = loc_span(self.side_get(i));
            let typ = self.m_b0(a);
            let named = self.m_b1(a);
            let id = self.m_rh(a);
            let file = self.dl_tokens(self.m_lh(a + 1));
            let mut user = None;
            let (lk, data) = match typ {
                0 => {
                    // page: "N" + the page spec
                    let spec = self.dl_tokens(self.m_lh(a + 2));
                    let mut d = id.to_string().into_bytes();
                    d.push(b' ');
                    d.extend_from_slice(&spec);
                    (LinkKind::GotoPage, d)
                }
                1 if named % 2 == 1 => (LinkKind::GotoName, self.dl_tokens(id)),
                1 => (LinkKind::GotoNum, id.to_string().into_bytes()),
                2 => (
                    LinkKind::Thread,
                    if named % 2 == 1 {
                        self.dl_tokens(id)
                    } else {
                        id.to_string().into_bytes()
                    },
                ),
                _ => {
                    let raw = self.dl_tokens(self.m_lh(a + 2));
                    // A `user` action is the rest of the annotation's
                    // dictionary, its `/Subtype` included (pdfTeX writes
                    // none for it): a widget (hyperref's form fields) has
                    // no link border.
                    let mut dict = attr.clone();
                    dict.push(b'\n');
                    dict.extend_from_slice(&raw);
                    user = Some(if pdfdict::is_link_annot(&dict) {
                        LinkBorder::of_annot(&dict)
                    } else {
                        LinkBorder::none()
                    });
                    match uri_of(&raw) {
                        Some(u) => (LinkKind::Uri, u),
                        None => (LinkKind::Raw, raw),
                    }
                }
            };
            // `/Type /Annot /Subtype /Link`, the attr, `/Rect`, `/A <<…>>`
            borders.push(user.unwrap_or_else(|| LinkBorder::of_annot(&attr)));
            page.links.push(Link {
                rect,
                span,
                kind: lk,
                file,
                data,
            });
            k = self.m_rh(k);
        }
        page.set_link_borders(borders);
        let mut k = self.pdf_dest_list;
        guard = 0;
        while k != 0 && guard < 1_000_000 {
            guard += 1;
            let objnum = self.m_lh(k);
            let i = self.obj_tab[objnum as usize].int4; // obj_dest_ptr
            let named = self.m_b1(i + 5) > 0;
            let id = self.m_rh(i + 5);
            let name = if named {
                self.dl_tokens(id)
            } else {
                id.to_string().into_bytes()
            };
            let kind = self.m_b0(i + 5);
            // Only the words pdfTeX writes for this kind (`pdf_print_dests`'
            // `/XYZ left top zoom`, `/FitH top`, `/FitV left`, `/FitR` the
            // rectangle): `do_dest` sets just those unless a matrix is in
            // use, and `\pdfdest` sets the zoom for `xyz` alone. The others
            // hold whatever the node's memory held before (`get_node` does
            // not clear it; `pdf_bottom` of an `xyz` dest is never set), so
            // a restored run and a run from scratch differ there.
            let (left, top, right_bottom, zoom) = match kind {
                0 => (true, true, false, true),       // xyz
                2 | 5 => (false, true, false, false), // fith, fitbh
                3 | 6 => (true, false, false, false), // fitv, fitbv
                7 => (true, true, true, false),       // fitr
                _ => (false, false, false, false),    // fit, fitb
            };
            let word = |on: bool, at: i32, g: &mut Globals| {
                if on {
                    let v = g.m_int(at);
                    scale(v, g)
                } else {
                    0
                }
            };
            let rect = [
                word(left, i + 1, self),
                word(top, i + 2, self),
                word(right_bottom, i + 3, self),
                word(right_bottom, i + 4, self),
            ];
            page.dests.push(Dest {
                named,
                name,
                kind: kind as u8,
                rect,
                zoom: if zoom { self.m_lh(i + 6) } else { 0 },
            });
            k = self.m_rh(k);
        }
    }
}

/// A path the engine found (maybe relative to its working directory), made
/// absolute.
fn absolute(name: &[u8]) -> String {
    let p = String::from_utf8_lossy(name).into_owned();
    if p.starts_with('/') {
        return p;
    }
    match std::env::current_dir() {
        Ok(d) => d
            .join(p.trim_start_matches("./"))
            .to_string_lossy()
            .into_owned(),
        Err(_) => p,
    }
}

/// The URI of a `/S/URI/URI(...)` action, unescaped.
fn uri_of(raw: &[u8]) -> Option<Vec<u8>> {
    let p = raw.windows(5).position(|w| w == b"/URI(")?;
    let mut out = Vec::new();
    let mut depth = 1;
    let mut i = p + 5;
    while i < raw.len() {
        let c = raw[i];
        match c {
            b'\\' if i + 1 < raw.len() => {
                i += 1;
                out.push(match raw[i] {
                    b'n' => b'\n',
                    b'r' => b'\r',
                    b't' => b'\t',
                    o => o,
                });
            }
            b'(' => {
                depth += 1;
                out.push(c);
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(out);
                }
                out.push(c);
            }
            _ => out.push(c),
        }
        i += 1;
    }
    None
}

// ---------------------------------------------------------------------------
// resources

impl Globals {
    /// Whether each font of `fonts` (`/F<f>` and the key a page was shipped
    /// with) has that key as the writer makes it now, from this state and
    /// the font files as they are (lane INCR-AUDIT-3). A key is made from
    /// the font's program, encoding and map entry, read when a page first
    /// uses the font: no checkpoint's key covers those files (pdfTeX reads
    /// a Type 1 font's file only as the PDF ends), so pages kept from
    /// another process hold only while this answers `true`.
    pub fn dl_fonts_hold(&mut self, fonts: &[(u32, [u8; 32])]) -> bool {
        enabled() && fonts.iter().all(|&(f, k)| self.dl_font_key(f) == k)
    }

    /// The key of font `/F<f>` as the engine has it now, describing it in
    /// the resource store the first time the key is seen.
    fn dl_font_key(&mut self, f: u32) -> [u8; 32] {
        if let Some(k) = with(|st| st.font_keys.get(&f).copied()).flatten() {
            return k;
        }
        let fi = f as i32;
        let ptr = if fi <= self.font_ptr {
            self.pdf_font_map[fi as usize]
        } else {
            0
        };
        let fm = if ptr > 0 {
            self.with_fonts(|_, st| Some(st.map.fm(ptr).clone()))
        } else {
            None
        };
        let mut format = "none";
        let mut program: Arc<Vec<u8>> = Arc::new(Vec::new());
        let mut program_sha = sha256(&[]);
        let mut file = None;
        let mut names: Option<Arc<Vec<Vec<u8>>>> = None;
        let (mut slant, mut extend, mut ps_name) = (0, 0, Vec::new());
        // Type 3: pdfTeX's /FontMatrix, and the PK resolution
        let (mut t3_matrix, mut t3_dpi, mut problem) = (None, None, None);
        // a TrueType subfont: the character codes and the cmap
        let mut subfont: Option<(Vec<i32>, i16, i16)> = None;
        let kind = if fi <= self.font_ptr {
            self.dl_font_kind(fi)
        } else {
            FontKind::Mapped
        };
        // (a mapped font's key, as its map entry, the lookup of its file and
        // the file make it: `compile_scope`)
        let ident = (kind == FontKind::Mapped).then(|| font_ident(fm.as_ref()));
        if let Some(id) = &ident {
            let kept = with(|st| {
                st.font_memo
                    .get(id)
                    .filter(|m| m.compile == st.compile && st.fonts.contains_key(&m.key))
                    .map(|m| m.key)
            })
            .flatten();
            if let Some(key) = kept {
                with(|st| st.font_keys.insert(f, key));
                return key;
            }
        }
        let mut file_dep = None;
        let mut enc_dep = None;
        let tex_name = if fi <= self.font_ptr {
            self.str_bytes(self.font_name[fi as usize])
        } else {
            Vec::new()
        };
        let tex_size = if fi <= self.font_ptr {
            self.font_size[fi as usize]
        } else {
            0
        };
        if let Some(fm) = fm.as_ref().filter(|_| kind == FontKind::Mapped) {
            slant = fm.slant;
            extend = fm.extend;
            ps_name = fm.ps_name.clone().unwrap_or_default();
            let file_format = if fm.is_type1() {
                Some((Format::Type1, "type1"))
            } else if fm.is_truetype() {
                Some((Format::TrueType, "truetype"))
            } else if fm.is_opentype() {
                Some((Format::OpenType, "opentype"))
            } else {
                None
            };
            if let (Some((ff_format, name)), true) = (file_format, fm.is_included()) {
                if let Some(ff) = &fm.ff_name {
                    let ff = String::from_utf8_lossy(ff).into_owned();
                    let found = find_quietly(&ff, ff_format);
                    let mut sig = None;
                    if let Some(path) = &found {
                        if let Some((data, sha, s)) = read_program(path) {
                            program = data;
                            program_sha = sha;
                            format = name;
                            file = Some(path.clone());
                            sig = Some(s);
                        }
                    }
                    file_dep = Some((ff, ff_format, found, sig));
                }
            }
            if fm.is_truetype() && format == "none" {
                format = "truetype";
            } else if fm.is_opentype() && format == "none" {
                format = "opentype";
            }
            if let Some(c) = &fm.subfont {
                subfont = Some((c.clone(), fm.pid, fm.eid));
            }
            if let Some(enc) = &fm.encname {
                let name = String::from_utf8_lossy(enc).into_owned();
                let (n, k) = read_enc(&name);
                names = n;
                enc_dep = Some((name, k));
            }
        } else if kind != FontKind::Mapped {
            format = "type3";
            if let Some(enc) = fm.as_ref().and_then(|fm| fm.encname.clone()) {
                let name = String::from_utf8_lossy(&enc).into_owned();
                let (n, k) = read_enc(&name);
                names = n;
                // (Type 3 fonts' keys are made again after every restore:
                // the pages before the compile's restart hold the old one)
                with(|st| {
                    if st.type3_encs.get(&name) != Some(&k) {
                        st.fonts_made += 1;
                    }
                    st.type3_encs.insert(name, k)
                });
            }
            if kind == FontKind::Pgc {
                problem = Some("Type 3 font from a .pgc file".to_string());
            } else {
                let t3 = self.dl_type3(fi);
                t3_matrix = Some(t3.matrix);
                t3_dpi = Some(t3.dpi);
                match t3.program {
                    Some((path, data)) => {
                        program_sha = sha256(&data);
                        program = Arc::new(data);
                        file = Some(path);
                    }
                    None => problem = Some("Type 3 font without its PK file".to_string()),
                }
            }
        }
        if names.is_none() && format == "type1" {
            names = Some(builtin_encoding_of(&program, &program_sha));
        }
        let mut h = Sha256::new();
        h.update(b"display-list-v3 font\0");
        h.update(format.as_bytes());
        h.update(&[0]);
        h.update(&program_sha);
        if let Some(n) = &names {
            for g in n.iter() {
                h.update(g);
                h.update(&[0]);
            }
        }
        h.update(&slant.to_le_bytes());
        h.update(&extend.to_le_bytes());
        // (the formats 3.1 did not describe: their own parts of the key)
        if let Some(m) = &t3_matrix {
            h.update(b"\0matrix\0");
            h.update(m.as_bytes());
        }
        if let Some((codes, pid, eid)) = &subfont {
            h.update(b"\0subfont\0");
            for c in codes {
                h.update(&c.to_le_bytes());
            }
            h.update(&pid.to_le_bytes());
            h.update(&eid.to_le_bytes());
        }
        if let Some(p) = &problem {
            h.update(b"\0problem\0");
            h.update(p.as_bytes());
        }
        let key = h.finish();
        let known = with(|st| st.fonts.contains_key(&key)).unwrap_or(true);
        if !known {
            let prefix = if self.pdf_resname_prefix != 0 {
                self.str_bytes(self.pdf_resname_prefix)
            } else {
                Vec::new()
            };
            let lossy = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
            let mut info: Vec<(String, Json)> = vec![
                ("pdf_name".into(), js(format!("F{f}{}", lossy(&prefix)))),
                ("tex_name".into(), js(lossy(&tex_name))),
                ("tex_size".into(), Json::Int(tex_size as i64)),
                ("ps_name".into(), js(lossy(&ps_name))),
                ("format".into(), js(format)),
                // (a name that is not UTF-8 shown, spec §1: `os::name_shown`)
                (
                    "file".into(),
                    file.map(|f| js(crate::os::name_shown(&f).into_owned()))
                        .unwrap_or(Json::Null),
                ),
                ("program_sha256".into(), js(hex(&program_sha))),
                ("program_bytes".into(), Json::Int(program.len() as i64)),
                ("slant".into(), Json::Int(slant as i64)),
                ("extend".into(), Json::Int(extend as i64)),
                (
                    "font_matrix".into(),
                    if slant != 0 || extend != 0 {
                        font_matrix(&program, slant, extend)
                            .map(js)
                            .unwrap_or(Json::Null)
                    } else {
                        Json::Null
                    },
                ),
                (
                    "encoding".into(),
                    names
                        .map(|n| Json::Arr(n.iter().map(|g| js(lossy(g))).collect()))
                        .unwrap_or(Json::Null),
                ),
            ];
            if let Some(m) = &t3_matrix {
                // pdfTeX's /FontMatrix of the Type 3 font, as it writes it
                if let Some(e) = info.iter_mut().find(|(k, _)| k == "font_matrix") {
                    e.1 = js(m.as_str());
                }
            }
            if let Some(d) = t3_dpi {
                info.push(("dpi".into(), Json::Int(d as i64)));
            }
            if let Some((codes, pid, eid)) = &subfont {
                info.push((
                    "subfont".into(),
                    Json::Arr(codes.iter().map(|&c| Json::Int(c as i64)).collect()),
                ));
                info.push((
                    "cmap".into(),
                    Json::Arr(vec![Json::Int(*pid as i64), Json::Int(*eid as i64)]),
                ));
            }
            if let Some(p) = &problem {
                info.push(("problem".into(), js(p.as_str())));
            }
            let info = Json::Obj(info);
            with(|st| {
                st.fonts.insert(
                    key,
                    FontRes {
                        info,
                        program,
                        format,
                        problem,
                    },
                )
            });
        }
        with(|st| {
            st.font_keys.insert(f, key);
            if let Some(id) = ident {
                let made = FontMemo {
                    key,
                    file: file_dep,
                    sha: program_sha,
                    enc: enc_dep,
                    compile: st.compile,
                };
                // (`fonts_asked` holds for one made again the same)
                let same = |m: &FontMemo| {
                    (&m.key, &m.file, &m.sha, &m.enc)
                        == (&made.key, &made.file, &made.sha, &made.enc)
                };
                if !st.font_memo.get(&id).is_some_and(same) {
                    st.fonts_made += 1;
                }
                st.font_memo.insert(id, made);
            }
        });
        key
    }

    /// How pdfTeX writes font `f` (writefont.c's `dopdffont`): from its map
    /// entry, or as Type 3 from a `.pgc` file if there is one, else from its
    /// PK file.
    fn dl_font_kind(&mut self, f: i32) -> FontKind {
        if let Some(k) = with(|st| st.font_kinds.get(&(f as u32)).copied()).flatten() {
            return k;
        }
        let ptr = self.pdf_font_map[f as usize];
        let mapped = ptr > 0 && self.with_fonts(|_, st| !st.map.fm(ptr).is_pk());
        let kind = if mapped {
            FontKind::Mapped
        } else {
            let mut pgc = self.c_string(self.font_name[f as usize]);
            pgc.extend_from_slice(b".pgc");
            if find_quietly(&String::from_utf8_lossy(&pgc), Format::MiscFonts).is_some() {
                FontKind::Pgc
            } else {
                FontKind::Pk
            }
        };
        with(|st| st.font_kinds.insert(f as u32, kind));
        kind
    }

    /// A PK font's Type 3 description: pdfTeX's `/FontMatrix`
    /// (`pdfprintreal(pk_font_scale, 5)` twice), the resolution writet3
    /// asks for, and the glyph bitmaps of its PK file, if kpathsea finds
    /// the file without running mktexpk (which the engine runs only when
    /// it writes the font, at the end of the document).
    fn dl_type3(&mut self, f: i32) -> Type3 {
        let saved = self.scaled_out;
        let scale = self.get_pk_font_scale(f);
        self.scaled_out = saved;
        let s = format_real(scale, 5);
        let matrix = format!("{s} 0 0 {s} 0 0");
        let dpi = self.pk_dpi(f);
        let name = self.c_string(self.font_name[f as usize]);
        let found = find_type3(&name, dpi);
        // (the PK file, looked up again by every compile: `compile_scope`)
        let k = KeyFile::of(found.clone());
        with(|st| {
            st.fonts_made += 1;
            st.type3_files.insert((name.clone(), dpi), k)
        });
        let program = found.and_then(|path| {
            let (data, _, _) = read_program(&path)?;
            crate::pdftex::writet3::type3_bitmap_program(data.as_ref().clone()).map(|p| (path, p))
        });
        Type3 {
            matrix,
            dpi,
            program,
        }
    }

    /// What image `/Im<n>` reads of the state it is drawn in
    /// ([`interp::Env::image_reads`]): for an included PDF page, what its
    /// content paints with before it sets it, read from the file (silently:
    /// xpdf's messages are pdfTeX's only when pdfTeX reads). A file that
    /// cannot be read may read anything.
    fn dl_image_reads(&mut self, n: u32) -> u32 {
        use crate::pdftex::images::ImageData;
        use crate::pdftex::xpdf;
        use reads::{Res, XObject};
        let Some(key) = self.dl_image_key(n) else {
            return interp::state::ALL;
        };
        if let Some(r) = with(|st| st.image_reads.get(&key).copied()).flatten() {
            return r;
        }
        let Some(img) = self.dl_ximage(n) else {
            return interp::state::ALL;
        };
        let pdf = crate::pdftex::with_state(|st| {
            let e = st.img.images.get(img as usize)?;
            match &e.data {
                ImageData::Pdf(p) => Some((e.file.clone(), p.selected_page)),
                _ => None,
            }
        });
        let r = match pdf {
            None => 0,
            Some((None, _)) => interp::state::ALL,
            Some((Some(file), page)) if xpdf::LINKED => {
                xpdf::set_quiet(true);
                let doc = xpdf::Doc::open(&file);
                let r = if !doc.ok() || page < 1 || page > doc.num_pages() {
                    interp::state::ALL
                } else {
                    let stream = |o: &xpdf::Obj| -> Vec<u8> {
                        if o.is_stream() {
                            o.stream_bytes(false)
                        } else if o.is_array() {
                            let mut v = Vec::new();
                            for i in 0..o.array_len() {
                                let s = o.array_get(i);
                                if s.is_stream() {
                                    v.extend_from_slice(&s.stream_bytes(false));
                                    v.push(b'\n');
                                }
                            }
                            v
                        } else {
                            Vec::new()
                        }
                    };
                    let content = stream(&doc.page_contents(page));
                    // resource dictionaries by handle: the page's, then the
                    // forms' as they are drawn
                    let mut res: Vec<Option<xpdf::Obj>> = vec![doc.page_resources(page)];
                    let mut lookup = |h: usize, kind: Res, name: &[u8]| -> XObject {
                        if kind == Res::Font {
                            // (a font not found is taken as a Type 3 one)
                            let f = match res.get(h) {
                                Some(Some(r)) if r.is_dict() => r.dict_lookup(b"Font"),
                                _ => return XObject::Unknown,
                            };
                            if !f.is_dict() {
                                return XObject::Unknown;
                            }
                            let o = f.dict_lookup(name);
                            if !o.is_dict() {
                                return XObject::Unknown;
                            }
                            let sub = o.dict_lookup(b"Subtype");
                            return XObject::Font {
                                type3: !sub.is_name() || sub.get_name() == b"Type3",
                            };
                        }
                        let x = match res.get(h) {
                            Some(Some(r)) if r.is_dict() => r.dict_lookup(b"XObject"),
                            _ => return XObject::Unknown,
                        };
                        if !x.is_dict() {
                            return XObject::Unknown;
                        }
                        let o = x.dict_lookup(name);
                        if !o.is_stream() {
                            return XObject::Unknown;
                        }
                        let d = o.stream_dict();
                        let sub = d.dict_lookup(b"Subtype");
                        match sub.is_name().then(|| sub.get_name()).as_deref() {
                            Some(b"Image") => {
                                let m = d.dict_lookup(b"ImageMask");
                                XObject::Image {
                                    mask: m.is_bool() && m.get_bool(),
                                }
                            }
                            Some(b"Form") => {
                                let r = d.dict_lookup(b"Resources");
                                let handle = if r.is_dict() {
                                    res.push(Some(r));
                                    res.len() - 1
                                } else {
                                    h
                                };
                                XObject::Form {
                                    content: o.stream_bytes(false),
                                    resources: handle,
                                }
                            }
                            _ => XObject::Unknown,
                        }
                    };
                    reads::page_reads(&content, 0, &mut lookup)
                };
                drop(doc);
                xpdf::set_quiet(false);
                r
            }
            Some(_) => interp::state::ALL,
        };
        with(|st| st.image_reads.insert(key, r));
        r
    }

    /// The image number (`obj_ximage_data`) of `/Im<n>` in the page's
    /// ximage list.
    fn dl_ximage(&self, n: u32) -> Option<i32> {
        let mut k = self.pdf_ximage_list;
        while k != 0 {
            let obj = self.m_lh(k);
            if self.obj_tab[obj as usize].int0 as u32 == n {
                let data_ptr = self.obj_tab[obj as usize].int4;
                return Some(self.pdf_mem[(data_ptr + 4) as usize]);
            }
            k = self.m_rh(k);
        }
        None
    }

    /// The key of image `/Im<n>` as the engine has it now (describing it in
    /// the resource store), or `None` if the page's image list lacks it.
    fn dl_image_key(&mut self, n: u32) -> Option<[u8; 32]> {
        if let Some(k) = with(|st| st.image_keys.get(&n).copied()).flatten() {
            return Some(k);
        }
        // The page's ximage list names the object; obj_info is n.
        let mut k = self.pdf_ximage_list;
        let mut img = None;
        while k != 0 {
            let obj = self.m_lh(k);
            if self.obj_tab[obj as usize].int0 as u32 == n {
                let data_ptr = self.obj_tab[obj as usize].int4;
                img = Some(self.pdf_mem[(data_ptr + 4) as usize]);
                break;
            }
            k = self.m_rh(k);
        }
        let img = img?;
        let info = self.dl_image_info(img);
        let file = info.str_field("file").map(str::to_string);
        // The file's identity (protocol §5.2): its size, modification and
        // status-change times, inode and device. A file rewritten in place
        // with bytes of the same size and its old modification time put
        // back (`cp -p`) has a new status-change time, which no user call
        // can set (#2445's review, the #2296 ruling).
        let stat = file
            .as_deref()
            .and_then(|f| std::fs::metadata(f).ok())
            .map(|m| crate::os::file_stat(&m));
        let mut h = Sha256::new();
        h.update(b"display-list-v3 image\0");
        h.update(info.to_string().as_bytes());
        match stat {
            Some(s) => {
                h.update(&s.size.to_le_bytes());
                h.update(&s.mtime_ns.to_le_bytes());
                h.update(&s.ctime_ns.to_le_bytes());
                h.update(&s.ino.to_le_bytes());
                h.update(&s.dev.to_le_bytes());
            }
            None => h.update(&[0]),
        }
        let key = h.finish();
        with(|st| {
            st.images.entry(key).or_insert(info);
            st.image_keys.insert(n, key);
        });
        Some(key)
    }

    fn dl_image_info(&mut self, img: i32) -> Json {
        use crate::pdftex::images::{
            ImageData, IMAGE_TYPE_JBIG2, IMAGE_TYPE_JPG, IMAGE_TYPE_PDF, IMAGE_TYPE_PNG,
        };
        crate::pdftex::with_state(|st| {
            let Some(e) = st.img.images.get(img as usize) else {
                return Json::Null;
            };
            // By what `read_image` found, which `delete_image` (once the
            // XObject is written) does not take: `image_type` and `file`,
            // not `data` and `name`.
            let typ = match e.image_type {
                IMAGE_TYPE_PDF => "pdf",
                IMAGE_TYPE_PNG => "png",
                IMAGE_TYPE_JPG => "jpeg",
                IMAGE_TYPE_JBIG2 => "jbig2",
                _ => "none",
            };
            // A PDF page's box in bp, as the PDF gives it (protocol §5.2):
            // pdfTeX's own fields hold it in scaled points (`bp2int`).
            // Rounded to 1e-4 bp, which drops only the f32's binary tail.
            let bp = |v: f32| Json::Num((v as f64 * 1e4).round() / 1e4);
            let (width, height) = match &e.data {
                ImageData::Pdf(p) => (bp(p.box_bp[2]), bp(p.box_bp[3])),
                _ => (Json::Int(e.width as i64), Json::Int(e.height as i64)),
            };
            let mut extra = match &e.data {
                ImageData::Pdf(p) => vec![
                    ("page".to_string(), Json::Int(p.selected_page as i64)),
                    (
                        "page_box".to_string(),
                        js(match p.page_box {
                            1 => "media",
                            2 => "crop",
                            3 => "bleed",
                            4 => "trim",
                            5 => "art",
                            _ => "crop",
                        }),
                    ),
                    ("orig_x".to_string(), bp(p.box_bp[0])),
                    ("orig_y".to_string(), bp(p.box_bp[1])),
                ],
                _ => vec![],
            };
            // The form has a /Group (its attr's, or the page's own, which
            // pdftoepdf copies): sent only then, so that the key of any
            // other image stays what it was.
            if let ImageData::Pdf(p) = &e.data {
                if p.attr_group || e.group_ref != 0 {
                    extra.push(("group".to_string(), Json::Bool(true)));
                }
            }
            let mut kv = vec![
                ("type".to_string(), js(typ)),
                (
                    "file".to_string(),
                    e.file
                        .as_ref()
                        .map(|n| js(absolute(n)))
                        .unwrap_or(Json::Null),
                ),
                ("width".to_string(), width),
                ("height".to_string(), height),
                ("rotate".to_string(), Json::Int(e.rotate as i64)),
                ("x_res".to_string(), Json::Int(e.x_res as i64)),
                ("y_res".to_string(), Json::Int(e.y_res as i64)),
            ];
            kv.extend(extra);
            // graphicx's `interpolate=true` (`attr{/Interpolate true}`): the
            // image XObject's `/Interpolate true` (§5.2); recorded when the
            // image was read, as pdfTeX deletes the attr once it writes the
            // XObject (#2708). A PDF page is a form: no `/Interpolate`.
            if e.interpolate && e.image_type != IMAGE_TYPE_PDF {
                kv.push(("interpolate".to_string(), Json::Bool(true)));
            }
            Json::Obj(kv)
        })
    }
}

/// A page's boxes as the PDF gives them (`Globals::dl_page_boxes`).
struct PageBoxes {
    /// The MediaBox, its corners ordered; `None` where the page has none
    /// of its own (it inherits the `/Pages` node's, or has none) or one the
    /// display list cannot read (an indirect reference, an empty box).
    media: Option<[Fx; 4]>,
    rotate: i64,
    /// It has no `/Rotate` of its own.
    rotate_inherited: bool,
    /// What makes the page INCOMPLETE besides the MediaBox.
    problem: Option<&'static str>,
}

/// A rectangle as a box: its corners ordered (a reader takes any two
/// opposite corners, PDF 32000-1 §7.9.5); `None` if it has no area.
fn page_box(r: [Fx; 4]) -> Option<[Fx; 4]> {
    let b = [
        r[0].min(r[2]),
        r[1].min(r[3]),
        r[0].max(r[2]),
        r[1].max(r[3]),
    ];
    (b[0] < b[2] && b[1] < b[3]).then_some(b)
}

/// The value of the last top-level `/Rotate` key whose value is an integer,
/// in a PDF dictionary's entries as `\pdfpageattr` or `\pdfpagesattr` gives
/// them (`/Rotate 90`, `/Rotate -90`; not a key in a string or a nested
/// dictionary, not a name that only starts with it).
fn last_rotate(b: &[u8]) -> Option<i64> {
    pdfdict::page_entries(b, b"Rotate")?
        .into_iter()
        .filter_map(pdfdict::integer)
        .next_back()
}

/// The PK file `dl_type3` draws font `name` at `dpi` from: one kpathsea
/// finds (making none) for that name, within pdfTeX's tolerance of `dpi`.
fn find_type3(name: &[u8], dpi: u32) -> Option<String> {
    crate::system::find_pk_quietly(&String::from_utf8_lossy(name), dpi)
        .filter(|g| {
            g.name == name
                && crate::pdftex::writet3::bitmap_tolerance(g.dpi as f32 as f64, dpi as f32 as f64)
        })
        .map(|g| g.path.to_string_lossy().into_owned())
}

/// A file the resolver finds, without it counting as a read of the run:
/// the writer's lookups are not the engine's (its read journal, which the
/// incremental system compares across runs, must not see them).
fn find_quietly(name: &str, format: Format) -> Option<String> {
    crate::system::lookup_again(&lookup_of(name, format))
}

/// The lookup of `name` as the writer makes it, its answer not known.
fn lookup_of(name: &str, format: Format) -> crate::system::Lookup {
    crate::system::Lookup {
        name: name.to_string(),
        format,
        must_exist: None,
        found: None,
    }
}

/// A font program, its SHA-256 and the file's signature taken before it
/// was read: read once per change of the file (a racy signature equals
/// nothing: the file is read again).
fn read_program(path: &str) -> Option<(Arc<Vec<u8>>, [u8; 32], StatSig)> {
    let sig = crate::fswatch::sig(path)?;
    if let Some(hit) = with(|st| {
        st.programs
            .get(path)
            .filter(|p| p.sig == sig)
            .map(|p| (p.data.clone(), p.sha))
    })
    .flatten()
    {
        return Some((hit.0, hit.1, sig));
    }
    let data = Arc::new(std::fs::read(path).ok()?);
    let sha = sha256(&data);
    with(|st| {
        st.programs.insert(
            path.to_string(),
            Program {
                sig,
                data: data.clone(),
                sha,
            },
        )
    });
    Some((data, sha, sig))
}

/// The `/FontMatrix` pdfTeX writes into the embedded font when the map
/// entry slants or extends it (writet1.c's `t1_modify_fm`: the font's own
/// matrix, slanted then x-scaled in C `float`, each entry printed `%g`), as
/// the PDF's text: "a b c d e f".
fn font_matrix(program: &[u8], slant: i32, extend: i32) -> Option<String> {
    let clear = cleartext(program);
    let p = clear.windows(11).position(|w| w == b"/FontMatrix")?;
    let rest = &clear[p + 11..];
    let open = rest.iter().position(|&c| c == b'[' || c == b'{')?;
    let close = rest.iter().position(|&c| c == b']' || c == b'}')?;
    let nums: Vec<f32> = std::str::from_utf8(rest.get(open + 1..close)?)
        .ok()?
        .split_whitespace()
        .filter_map(|t| t.parse::<f32>().ok())
        .collect();
    let mut a: [f32; 6] = nums.try_into().ok()?;
    if slant != 0 {
        let s = slant as f64 * 1E-3;
        a[0] = (a[0] as f64 + a[1] as f64 * s) as f32;
        a[2] = (a[2] as f64 + a[3] as f64 * s) as f32;
        a[4] = (a[4] as f64 + a[5] as f64 * s) as f32;
    }
    if extend != 0 {
        let e = extend as f64 * 1E-3;
        a[0] = (a[0] as f64 * e) as f32;
        a[2] = (a[2] as f64 * e) as f32;
        a[4] = (a[4] as f64 * e) as f32;
    }
    let parts: Vec<String> = a
        .iter()
        .map(|&x| String::from_utf8_lossy(&crate::pdftex::cfmt::fmt_g(x as f64)).into_owned())
        .collect();
    Some(parts.join(" "))
}

/// The clear-text part of a Type 1 program (PFB segment 1, or a PFA up to
/// `eexec`).
fn cleartext(program: &[u8]) -> &[u8] {
    if program.first() == Some(&0x80) && program.len() > 6 {
        let len = u32::from_le_bytes([program[2], program[3], program[4], program[5]]) as usize;
        &program[6..(6 + len).min(program.len())]
    } else {
        let end = program
            .windows(5)
            .position(|w| w == b"eexec")
            .unwrap_or(program.len());
        &program[..end]
    }
}

/// The glyph names of an encoding file (`/Name [ /a /b ... ] def`), read as
/// writet1.c's `load_enc_file` reads them (without its log output).
fn read_enc(name: &str) -> (Option<Arc<Vec<Vec<u8>>>>, KeyFile) {
    // (looked up each time, its bytes read once per change of the file:
    // an encoding changed in a session is read again, `compile_scope`)
    let found = find_quietly(name, Format::Enc);
    let read = found.as_deref().and_then(read_program);
    let k = KeyFile {
        found,
        sha: read.as_ref().map_or_else(|| sha256(&[]), |r| r.1),
    };
    let Some((data, sha, _)) = read else {
        return (None, k);
    };
    if let Some(hit) = with(|st| st.encodings.get(&sha).cloned()).flatten() {
        return (hit, k);
    }
    let names = parse_enc(&data).map(Arc::new);
    with(|st| st.encodings.insert(sha, names.clone()));
    (names, k)
}

/// `read_enc`'s parse of an encoding file's bytes.
fn parse_enc(data: &[u8]) -> Option<Vec<Vec<u8>>> {
    let mut out = vec![b".notdef".to_vec(); 256];
    // Strip comments, then take the names between the first `[` and `]`.
    let mut text = Vec::with_capacity(data.len());
    let mut in_comment = false;
    for &c in data {
        match c {
            b'%' => in_comment = true,
            b'\n' | b'\r' => {
                in_comment = false;
                text.push(b' ');
            }
            _ if !in_comment => text.push(c),
            _ => {}
        }
    }
    let open = text.iter().position(|&c| c == b'[')?;
    let close = open + text[open..].iter().position(|&c| c == b']')?;
    let mut i = 0;
    for tok in text[open + 1..close].split(|&c| c == b'/' || c == b' ' || c == b'\t') {
        if tok.is_empty() {
            continue;
        }
        if i < 256 {
            out[i] = tok.to_vec();
        }
        i += 1;
    }
    Some(out)
}

/// A Type 1 font's built-in `/Encoding` (from the clear-text part of a
/// PFB or PFA): `StandardEncoding` or `dup <code> /<name> put` entries.
/// [`builtin_encoding`] of a program whose SHA-256 is `sha`, worked out once
/// per program: every restore forgets the fonts' keys (`restored`), and the
/// next page worked them out again, decrypting each Type 1 program's
/// cleartext for its encoding (0.2 ms of every keystroke on a 1,000-page
/// hyperref document; lane P4-PAGE-COST).
fn builtin_encoding_of(program: &[u8], sha: &[u8; 32]) -> Arc<Vec<Vec<u8>>> {
    if let Some(hit) = with(|st| st.builtin_encodings.get(sha).cloned()).flatten() {
        return hit;
    }
    let names = Arc::new(builtin_encoding(program));
    with(|st| st.builtin_encodings.insert(*sha, names.clone()));
    names
}

fn builtin_encoding(program: &[u8]) -> Vec<Vec<u8>> {
    let clear = cleartext(program);
    let mut out = vec![b".notdef".to_vec(); 256];
    let Some(p) = clear.windows(9).position(|w| w == b"/Encoding") else {
        return out;
    };
    let rest = &clear[p + 9..];
    let head: Vec<u8> = rest
        .iter()
        .copied()
        .skip_while(|c| c.is_ascii_whitespace())
        .take(16)
        .collect();
    if head.starts_with(b"StandardEncoding") {
        for (i, g) in out.iter_mut().enumerate() {
            let n = crate::pdftex::writet1::standard_glyph_name(i);
            if n != b".notdef" {
                *g = n.to_vec();
            }
        }
        return out;
    }
    // The vector ends at the first `def` token (`/.notdef` is not one).
    let toks: Vec<&[u8]> = ps_tokens(rest).take_while(|t| *t != b"def").collect();
    if toks.first() == Some(&&b"["[..]) {
        let mut i = 0;
        for t in &toks[1..] {
            if *t == b"]" {
                break;
            }
            if let Some(name) = t.strip_prefix(b"/") {
                if i < 256 {
                    out[i] = name.to_vec();
                }
                i += 1;
            }
        }
        return out;
    }
    // pdfTeX's `t1_builtin_enc` matches `sscanf(p, "dup %i%255s put")`, so
    // `dup 1/uni6301 put` (no space before the name) is an entry too.
    for w in toks.windows(4) {
        if w[0] == b"dup" && w[3] == b"put" && w[2].starts_with(b"/") {
            if let Some(code) = c_int(w[1]).filter(|c| (0..256).contains(c)) {
                out[code as usize] = w[2][1..].to_vec();
            }
        }
    }
    out
}

/// PostScript tokens of `s`: whitespace separates tokens, `[ ] { }` are
/// tokens of their own, `%` starts a comment, and `/`, `(` and `<` start a
/// new token even with no whitespace before them (a string or hex string
/// is one token).
fn ps_tokens(s: &[u8]) -> impl Iterator<Item = &[u8]> {
    let delim = |c: u8| c.is_ascii_whitespace() || b"[]{}()<>/%".contains(&c);
    let mut i = 0;
    std::iter::from_fn(move || {
        while i < s.len() {
            if s[i].is_ascii_whitespace() {
                i += 1;
            } else if s[i] == b'%' {
                while i < s.len() && s[i] != b'\n' && s[i] != b'\r' {
                    i += 1;
                }
            } else {
                break;
            }
        }
        if i >= s.len() {
            return None;
        }
        let start = i;
        match s[i] {
            b'[' | b']' | b'{' | b'}' | b')' | b'>' => i += 1,
            b'(' => {
                let mut depth = 0usize;
                while i < s.len() {
                    match s[i] {
                        b'\\' => i += 1,
                        b'(' => depth += 1,
                        b')' => {
                            depth -= 1;
                            if depth == 0 {
                                i += 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
            }
            b'<' => {
                i += 1;
                if s.get(i) == Some(&b'<') {
                    i += 1;
                } else {
                    while i < s.len() && s[i] != b'>' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            c => {
                i += 1;
                if c == b'/' && s.get(i) == Some(&b'/') {
                    i += 1;
                }
                while i < s.len() && !delim(s[i]) {
                    i += 1;
                }
            }
        }
        i = i.min(s.len());
        Some(&s[start..i])
    })
}

/// C's `%i`, as pdfTeX's `sscanf` reads the code: decimal, `0x` hex or
/// leading-`0` octal, optionally signed.
fn c_int(t: &[u8]) -> Option<i64> {
    let s = std::str::from_utf8(t).ok()?;
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let v = if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()?
    } else if s.len() > 1 && s.starts_with('0') {
        i64::from_str_radix(&s[1..], 8).ok()?
    } else {
        s.parse().ok()?
    };
    Some(if neg { -v } else { v })
}

/// A shading pattern as FILL_PATTERN carries it (spec §4.11): `dict` is
/// `<< /PatternType 2 /Matrix [m] /Shading 6 0 R >>` and `content` the
/// shading, object 6 of the one-page PDF the client draws it from: its
/// dictionary (`attr` and the data's `/Length`) and stream.
fn shading_pattern(m: [f64; 6], attr: &[u8], data: &[u8]) -> interp::Pattern {
    let m: Vec<String> = m.iter().map(|x| format!("{x}")).collect();
    let dict = format!(
        "<< /PatternType 2 /Matrix [{}] /Shading 6 0 R >>",
        m.join(" ")
    );
    let mut content = b"<<".to_vec();
    content.extend_from_slice(attr);
    content.extend_from_slice(format!(" /Length {} >>\nstream\n", data.len()).as_bytes());
    content.extend_from_slice(data);
    content.extend_from_slice(b"\nendstream");
    interp::Pattern {
        dict: dict.into_bytes(),
        content,
    }
}

#[cfg(test)]
mod tests {
    /// A shading pattern goes as FILL_PATTERN's dictionary, naming object
    /// 6, and the shading as that object (spec §4.11).
    #[test]
    fn a_shading_pattern_names_its_shading_as_object_6() {
        let p = super::shading_pattern(
            [1.0, 0.0, 0.0, 1.0, 0.0, 22.27989],
            b"/ShadingType 4 /ColorSpace /DeviceGray",
            b"\x00\x01",
        );
        assert_eq!(
            p.dict,
            b"<< /PatternType 2 /Matrix [1 0 0 1 0 22.27989] /Shading 6 0 R >>"
        );
        assert_eq!(
            p.content,
            b"<</ShadingType 4 /ColorSpace /DeviceGray /Length 2 >>\nstream\n\x00\x01\nendstream"
        );
    }

    use super::*;

    #[test]
    fn an_image_attr_that_interpolates() {
        assert!(crate::pdftex::images::interpolates(b"/Interpolate true"));
        assert!(crate::pdftex::images::interpolates(
            b"/Decode[1 0]/Interpolate true"
        ));
        assert!(crate::pdftex::images::interpolates(
            b"/Group<</S/Transparency/K false/I false>>/Interpolate  true"
        ));
        assert!(!crate::pdftex::images::interpolates(b"/Interpolate false"));
        assert!(!crate::pdftex::images::interpolates(b""));
    }

    /// `Globals::file_level` finds what walking the input stack finds, on
    /// random sequences of the pushes and pops TeX makes: token lists
    /// (`begin_token_list`, state `token_list`, `index` its token type)
    /// and `begin_file_reading` levels (`index:=in_open`; real files,
    /// `\read` levels and pseudo files by `name`), with the hint left from
    /// each previous call, and with a hint from another stack (a restore).
    #[test]
    fn file_level_finds_what_the_walk_finds() {
        use crate::generated::consts::token_list;
        use crate::generated::types::in_state_record;
        let mut g = Globals::new();
        let is_file = |r: &in_state_record| r.state_field != 0 && r.name_field > 17;
        let walk = |g: &Globals| {
            (0..g.input_ptr as usize)
                .rev()
                .map(|k| g.input_stack[k])
                .find(|r| is_file(r))
        };
        let hint = AtomicUsize::new(usize::MAX);
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut rnd = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        // the bottom level: the terminal
        g.input_ptr = 0;
        g.in_open = 0;
        g.cur_input = in_state_record {
            state_field: 1,
            index_field: 0,
            name_field: 0,
            ..Default::default()
        };
        let mut checked = 0;
        for step in 0..200_000 {
            let push = g.input_ptr < 60 && (g.input_ptr == 0 || rnd(100) < 52);
            if push {
                let k = g.input_ptr as usize;
                g.input_stack[k] = g.cur_input;
                g.input_ptr += 1;
                g.cur_input = if rnd(5) == 0 && g.in_open < 14 {
                    g.in_open += 1;
                    let name = match rnd(6) {
                        0 => 1 + rnd(17) as i32, // `\read`, the terminal
                        1 => 18 + rnd(2) as i32, // a pseudo file
                        _ => 100 + rnd(1000) as i32,
                    };
                    in_state_record {
                        state_field: 1 + rnd(3) as i32,
                        index_field: g.in_open,
                        name_field: name,
                        ..Default::default()
                    }
                } else {
                    in_state_record {
                        state_field: token_list,
                        index_field: rnd(20) as i32,
                        name_field: rnd(2000) as i32,
                        ..Default::default()
                    }
                };
            } else {
                if g.cur_input.state_field != token_list {
                    g.in_open -= 1;
                }
                g.input_ptr -= 1;
                g.cur_input = g.input_stack[g.input_ptr as usize];
            }
            if step % 997 == 0 {
                // a hint from another stack (a restore)
                hint.store(rnd(70) as usize, Ordering::Relaxed);
            }
            let want = walk(&g);
            let got = g.file_level(&hint, is_file);
            assert_eq!(
                got.map(|r| (r.index_field, r.name_field, r.state_field)),
                want.map(|r| (r.index_field, r.name_field, r.state_field)),
                "step {step}"
            );
            checked += want.is_some() as usize;
        }
        assert!(checked > 10_000, "too few file levels found: {checked}");
    }

    /// The eqtb locations above are the translation's: `pdf_ship_out`
    /// prints `count(k)` and `pdf_print_mag_bp` reads `mag` there.
    #[test]
    fn eqtb_locations_match_the_translation() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/generated");
        // (in name order: `read_dir`'s order is the file system's, and a
        // routine near the end of the last file read leaves fewer than the
        // 400 bytes read below)
        let mut paths: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        paths.sort();
        let mut all = String::new();
        for p in paths {
            all.push_str(&std::fs::read_to_string(p).unwrap());
        }
        // A routine indexes `eqtb` through its local view (web2rust
        // --array-view, crate::arena::ArrView): the same element.
        let all = all.replace("__av_eqtb[", "self.eqtb[");
        // Subscripts are wrapped in `crate::ix::U(...)` (web2rust
        // --index-type, src/ix.rs). `count_base` is a named macro constant;
        // `int_base+mag_code` is folded by TANGLE into one number.
        assert!(all.contains(
            "self.print_int(((self.eqtb[crate::ix::U((((count_base).wrapping_add(k)) - 1)"
        ));
        let mag_bp = all.split("pub fn pdf_print_mag_bp").nth(1).unwrap();
        assert!(mag_bp[..mag_bp.len().min(400)].contains(&format!(
            "self.eqtb[crate::ix::U((({MAG_LOC}i32) - 1) as usize)].int() != 1000i32"
        )));
    }

    /// `State::move_spans_of` leaves the table as rebuilding it whole did:
    /// random spans, retired ones and moves, against that rebuild.
    #[test]
    fn moving_spans_keeps_the_table_a_rebuild_makes() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut rnd = |n: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as u32
        };
        for round in 0..600 {
            // every other round about the line the index's table ends at
            let base = if round % 2 == 0 {
                0
            } else {
                SpanIndex::DENSE - 15
            };
            let mut st = State::new();
            for _ in 0..60 {
                let (f, l) = (1 + rnd(2), base + 1 + rnd(30));
                st.span_id(f, l);
            }
            for _ in 0..4 {
                let from = base + 1 + rnd(30);
                let old_end = from + rnd(4);
                let new_end = (from + rnd(6)).max(1);
                let f = 1 + rnd(2);
                // the rebuild, on a copy
                let mut spans = st.spans.clone();
                let retired_of = |st: &State| -> HashSet<u32> {
                    (1..=st.spans.len() as u32)
                        .filter(|&id| st.is_retired(id))
                        .collect()
                };
                let mut retired = retired_of(&st);
                let delta = new_end as i64 - old_end as i64;
                for (i, (file, line)) in spans.iter_mut().enumerate() {
                    if *file != f || *line < from {
                        continue;
                    }
                    if *line < old_end {
                        retired.insert(i as u32 + 1);
                    } else {
                        *line = (*line as i64 + delta).max(1) as u32;
                    }
                }
                let mut want: HashMap<(u32, u32), u32> = HashMap::new();
                for (i, &at) in spans.iter().enumerate() {
                    if !retired.contains(&(i as u32 + 1)) {
                        want.entry(at).or_insert(i as u32 + 1);
                    }
                }
                st.move_spans_of(f, from, old_end, new_end);
                assert_eq!(st.spans, spans);
                assert_eq!(retired_of(&st), retired);
                assert_eq!(st.span_ids.to_map(), want);
                // new spans after the move, as a compile makes them
                for _ in 0..10 {
                    let (f, l) = (1 + rnd(2), base + 1 + rnd(30));
                    st.span_id(f, l);
                }
            }
        }
    }

    /// `/Rotate` from `\pdfpageattr`/`\pdfpagesattr` text (spec §4.7).
    #[test]
    fn rotate_is_the_last_rotate_key() {
        assert_eq!(last_rotate(b"/Rotate 90"), Some(90));
        assert_eq!(
            last_rotate(b"/Group << /S /Transparency >>/Rotate -90 "),
            Some(-90)
        );
        assert_eq!(last_rotate(b"/Rotate 90 /Rotate 0"), Some(0));
        assert_eq!(last_rotate(b"/Rotate 180/CropBox [0 0 1 1]"), Some(180));
        for t in [
            &b""[..],
            b"/RotateX 9",
            b"/Rotate/Foo",
            b"/Rotate 9.5",
            b"/Rotate",
            b"/Rotate90 90",
            b"/Rotate90",
            b"/Rotate-90 0",
        ] {
            assert_eq!(last_rotate(t), None, "{}", String::from_utf8_lossy(t));
        }
        assert_eq!(last_rotate(b"/Rotate90 90 /Rotate 180"), Some(180));
        assert_eq!(flags::rotate(-90), 3 << flags::ROTATE_SHIFT);
        assert_eq!(flags::rotate(450), 1 << flags::ROTATE_SHIFT);
        assert_eq!(flags::rotate(45), 0);
        assert_eq!(
            flags::quarter_turns(flags::rotate(270) | flags::INCOMPLETE),
            3
        );
    }

    /// `form-state` (spec §4.3): a stream flagged FORM_STATE goes to a
    /// reader without it INCOMPLETE, to one with it as it is.
    #[test]
    fn a_reader_without_form_state_gets_form_state_pages_incomplete() {
        use flashtex_display_list::page::{flags, Page, StreamKind};
        let mut p = Page::new(StreamKind::Page, 0);
        p.flags = flags::FORM_STATE;
        let e = Emitted {
            form: false,
            index: 0,
            body: Arc::new(Body::new(p.encode())),
            hash: [0; 32],
            fonts: vec![],
            images: vec![],
            forms: vec![],
            spans: vec![],
        };
        for (form_state, want) in [
            (true, flags::FORM_STATE),
            (false, flags::FORM_STATE | flags::INCOMPLETE),
        ] {
            let mut peer = Peer {
                form_state,
                ..Peer::default()
            };
            let mut sent = vec![];
            assert!(peer.send(&e, &mut |k, b| {
                sent.push((k, b.to_vec()));
                true
            }));
            let (k, body) = sent.pop().unwrap();
            assert_eq!(k, kind::PAGE);
            assert_eq!(Page::decode(StreamKind::Page, &body).unwrap().flags, want);
        }
    }

    /// `compile_scope`: a font key kept from before holds until the compile
    /// ends, so that every page of it does not look its font files up again.
    /// (`ENABLED`, which the whole process shares, stays off.)
    #[test]
    fn a_kept_font_key_holds_until_the_compile_ends() {
        DL.with(|d| *d.borrow_mut() = Some(Box::new(State::new())));
        with(|st| {
            let m = FontMemo {
                key: [7; 32],
                file: None,
                sha: [0; 32],
                enc: None,
                compile: st.compile,
            };
            st.font_memo.insert(vec![1], m);
        });
        let holds = || with(|st| st.font_memo[&vec![1u8]].compile == st.compile).unwrap();
        for _ in 0..2 {
            let scope = CompileScope {
                on: true,
                changed: vouch_for_fonts(),
            };
            assert!(scope.font_changed().is_none());
            assert!(holds(), "in the compile");
            drop(scope);
            assert!(!holds(), "after it");
        }
        DL.with(|d| *d.borrow_mut() = None);
    }

    /// `move_lines`: spans after an edit move with their lines, spans of
    /// replaced lines are kept but not reused, and a reader is told where
    /// the spans it holds went. (The writer's state only: the hooks, which
    /// the process-wide `ENABLED` turns on, stay off.)
    #[test]
    fn spans_follow_moved_lines() {
        DL.with(|d| *d.borrow_mut() = Some(Box::new(State::new())));
        let (a, b, c) = with(|st| {
            let f = st.file_id(b"/p/main.tex");
            (st.span_id(f, 5), st.span_id(f, 10), st.span_id(f, 20))
        })
        .unwrap();
        let mut peer = Peer::default();
        assert!(peer.sources_for(&[a, b, c]).is_some());
        assert!(peer.moved_spans().is_none());
        // Old lines 8..12 became 8..9: three lines fewer.
        move_lines("/p/main.tex", 8, 12, 9);
        assert_eq!(span_location(a), Some((1, 5)));
        assert_eq!(span_location(b), Some((1, 10)));
        assert_eq!(span_location(c), Some((1, 17)));
        // New text on line 10 gets a span of its own; line 17 is c's.
        let (d, e) = with(|st| (st.span_id(1, 10), st.span_id(1, 17))).unwrap();
        assert_ne!(d, b);
        assert_eq!(e, c);
        let moved = peer.moved_spans().expect("c moved");
        let j = Json::parse(std::str::from_utf8(&moved).unwrap()).unwrap();
        let src = Sources::from_json(&j).unwrap();
        assert_eq!(src.spans, vec![(c, 1, 17)]);
        assert!(src.files.is_empty(), "the reader has the file already");
        assert!(peer.moved_spans().is_none());
        DL.with(|d| *d.borrow_mut() = None);
    }

    /// Lines cut and put back while no compile ran to its end: the spans of
    /// the pages kept name their lines again, and the reader is told so.
    #[test]
    fn spans_of_lines_cut_and_put_back_name_them_again() {
        DL.with(|d| *d.borrow_mut() = Some(Box::new(State::new())));
        let text = |t: &str| std::sync::Arc::new(t.as_bytes().to_vec());
        let (all, cut) = (text("a\nb\nc\nd\ne\n"), text("a\ne\n"));
        let path = "/p/main.tex";
        let spans: Vec<u32> = with(|st| {
            let f = st.file_id(path.as_bytes());
            (1..=5).map(|line| st.span_id(f, line)).collect()
        })
        .unwrap();
        let lines = || -> Vec<u32> {
            let at = spans.iter().map(|&s| span_location(s).unwrap().1);
            at.collect()
        };
        let mut peer = Peer {
            span_shift: true,
            ..Peer::default()
        };
        peer.sources_for(&spans);
        follow_text(path, &all, &cut, Some((2, 5, 2)));
        assert_eq!(lines(), [1, 2, 3, 4, 2]);
        let made = with(|st| st.span_id(1, 2)).unwrap();
        assert_eq!(made, spans[4], "the last line's span");
        follow_text(path, &cut, &all, Some((2, 2, 5)));
        assert_eq!(lines(), [1, 2, 3, 4, 5]);
        assert!(!peer.moved().is_empty());
        assert!(peer.spans.iter().all(|(&s, &at)| at == (1, s)));
        // (a compile without the lines ran to its end: its pages are kept)
        follow_text(path, &all, &cut, Some((2, 5, 2)));
        compile_ended();
        follow_text(path, &cut, &all, Some((2, 2, 5)));
        assert_eq!(span_location(spans[4]), Some((1, 5)));
        DL.with(|d| *d.borrow_mut() = None);
    }

    /// A line added near the top, then the file on disk without it but with
    /// another line changed: the lines between the two did not move.
    #[test]
    fn spans_between_two_changes_on_disk_stay_on_their_lines() {
        DL.with(|d| *d.borrow_mut() = Some(Box::new(State::new())));
        let text = |t: &str| std::sync::Arc::new(t.as_bytes().to_vec());
        let path = "/p/main.tex";
        let spans: Vec<u32> = with(|st| {
            let f = st.file_id(path.as_bytes());
            (1..=5).map(|line| st.span_id(f, line)).collect()
        })
        .unwrap();
        let added = text("a\nnew\nb\nc\nd\ne\n");
        follow_text(path, &text("a\nb\nc\nd\ne\n"), &added, Some((2, 2, 3)));
        follow_text(path, &added, &text("a\nb\nc\nD\ne\n"), None);
        for line in [1, 2, 3, 5] {
            assert_eq!(span_location(spans[line as usize - 1]), Some((1, line)));
        }
        DL.with(|d| *d.borrow_mut() = None);
    }

    /// `span-shift-v1` (spec §5.3.1): a reader sent `SPAN_SHIFT`s ends with
    /// exactly the spans one sent every moved span in `SOURCES` holds, over
    /// random edits (insertions, deletions, several per compile, two files)
    /// and new spans between them; and a line inserted near the top of a
    /// long file is one shift, not every later span.
    #[test]
    fn a_span_shift_reader_holds_what_a_full_resend_gives() {
        type Map = HashMap<u32, (u32, u32)>;
        fn take(map: &mut Map, frames: &[(u8, Vec<u8>)]) {
            for (k, body) in frames {
                let j = Json::parse(std::str::from_utf8(body).unwrap()).unwrap();
                match *k {
                    kind::SOURCES => {
                        for (s, f, l) in Sources::from_json(&j).unwrap().spans {
                            map.insert(s, (f, l));
                        }
                    }
                    kind::SPAN_SHIFT => {
                        let sh = SpanShifts::from_json(&j).unwrap();
                        for at in map.values_mut() {
                            *at = sh.apply(*at);
                        }
                    }
                    other => panic!("unexpected kind {other:#x}"),
                }
            }
        }
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut rnd = |n: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as u32
        };
        DL.with(|d| *d.borrow_mut() = Some(Box::new(State::new())));
        let paths = ["/p/main.tex", "/p/ch1.tex"];
        let ids: Vec<u32> =
            with(|st| paths.iter().map(|p| st.file_id(p.as_bytes())).collect()).unwrap();
        let (mut full, mut shifted) = (
            Peer::default(),
            Peer {
                span_shift: true,
                ..Peer::default()
            },
        );
        full.reset();
        shifted.reset();
        let (mut a, mut b): (Map, Map) = (HashMap::new(), HashMap::new());
        let (mut shift_frames, mut full_spans) = (0, 0);
        for _ in 0..300 {
            // a compile's pages: new spans, sent where they are
            let spans: Vec<u32> = with(|st| {
                (0..8)
                    .map(|_| st.span_id(ids[rnd(2) as usize], 1 + rnd(80)))
                    .collect()
            })
            .unwrap();
            for (peer, map) in [(&mut full, &mut a), (&mut shifted, &mut b)] {
                if let Some(src) = peer.sources_for(&spans) {
                    take(map, &[(kind::SOURCES, src)]);
                }
            }
            // edits, then the next compile says where the spans went
            for _ in 0..1 + rnd(3) {
                let from = 1 + rnd(80);
                let old_end = from + rnd(4);
                let new_end = from + rnd(6);
                move_lines(paths[rnd(2) as usize], from, old_end, new_end);
            }
            let (fa, fb) = (full.moved(), shifted.moved());
            assert!(fa.iter().all(|(k, _)| *k == kind::SOURCES));
            shift_frames += fb.iter().filter(|(k, _)| *k == kind::SPAN_SHIFT).count();
            full_spans += fa.len();
            take(&mut a, &fa);
            take(&mut b, &fb);
            assert_eq!(a, b, "the shifted reader's spans are the full re-send's");
            for (s, at) in &a {
                assert_eq!(
                    span_location(*s),
                    Some(*at),
                    "and they are where the host has them"
                );
            }
        }
        assert!(shift_frames > 0 && full_spans > 0);
        // A long file, a line inserted near its top: one shift, no span re-declared.
        let long: Vec<u32> =
            with(|st| (1..=20_000).map(|l| st.span_id(ids[0], 1000 + l)).collect()).unwrap();
        for (peer, map) in [(&mut full, &mut a), (&mut shifted, &mut b)] {
            if let Some(src) = peer.sources_for(&long) {
                take(map, &[(kind::SOURCES, src)]);
            }
            let _ = peer.moved();
        }
        move_lines(paths[0], 1001, 1001, 1002);
        let (fa, fb) = (full.moved(), shifted.moved());
        let declared = |frames: &[(u8, Vec<u8>)]| -> usize {
            frames
                .iter()
                .filter(|(k, _)| *k == kind::SOURCES)
                .map(|(_, b)| {
                    Sources::from_json(&Json::parse(std::str::from_utf8(b).unwrap()).unwrap())
                        .unwrap()
                        .spans
                        .len()
                })
                .sum()
        };
        assert!(
            declared(&fa) >= 20_000,
            "the full re-send declares every later span"
        );
        assert_eq!(declared(&fb), 0, "the shift places them all");
        assert_eq!(fb.iter().filter(|(k, _)| *k == kind::SPAN_SHIFT).count(), 1);
        take(&mut a, &fa);
        take(&mut b, &fb);
        assert_eq!(a, b);
        DL.with(|d| *d.borrow_mut() = None);
    }

    /// `same_place`: an edited line's retired span and its new one are the
    /// same place at the same column, now and after the line moves; other
    /// lines, columns and "no span" are not.
    #[test]
    fn a_retired_span_is_the_place_of_its_line() {
        DL.with(|d| *d.borrow_mut() = Some(Box::new(State::new())));
        let (old, other) = with(|st| {
            let f = st.file_id(b"/p/main.tex");
            (st.span_id(f, 8), st.span_id(f, 9))
        })
        .unwrap();
        // A letter typed on line 8: its span retires, new text has another.
        move_lines("/p/main.tex", 8, 9, 9);
        let new = with(|st| st.span_id(1, 8)).unwrap();
        assert_ne!(new, old);
        let at = |s: u32, col: u16| loc_pack(s, col);
        assert!(same_place(at(old, 332), at(new, 332)));
        assert!(!same_place(at(old, 332), at(new, 333)));
        assert!(!same_place(at(old, 332), at(other, 332)));
        assert!(!same_place(at(old, 332), 0));
        assert!(!same_place(at(old, 332), at(9999, 332)));
        // Two lines inserted above: both spans move to line 10 together.
        move_lines("/p/main.tex", 2, 2, 4);
        assert_eq!(span_location(old), Some((1, 10)));
        assert!(same_place(at(old, 332), at(new, 332)));
        DL.with(|d| *d.borrow_mut() = None);
        // without the writer, only equal entries
        assert!(!same_place(at(old, 332), at(new, 332)));
        assert!(same_place(at(old, 332), at(old, 332)));
    }

    /// A destination carries only the words pdfTeX writes for its kind.
    /// `get_node` does not clear a node, and `do_dest` leaves the rest of
    /// a dest node as the memory held it (`pdf_bottom` of an `xyz` dest
    /// is never set): a restored run and a run from scratch hold different
    /// values there (the fixture soundness test, conf-paper edit 0).
    #[test]
    fn a_dest_carries_only_the_words_its_kind_uses() {
        let mut g = Globals::new();
        // The dest list's one entry (node 100) names object 1, whose dest
        // node (200) is all stale words except what the kind sets.
        let (k, i) = (100i32, 200i32);
        // (the arrays a format load sizes)
        if g.mem.len() < 300 {
            g.mem.resize_len(300);
        }
        if g.obj_tab.len() < 2 {
            g.obj_tab.resize_len(2);
        }
        let dest = |g: &mut Globals, kind: i32| -> Dest {
            for w in 0..7 {
                g.mem[(i + w) as usize].set_int(0x5a5a + w);
                g.mem[(i + w) as usize].set_hh_lh(0x3c3c + w);
            }
            g.mem[(i + 1) as usize].set_int(1000); // pdf_left
            g.mem[(i + 2) as usize].set_int(2000); // pdf_top
            g.mem[(i + 5) as usize].set_hh_b0(kind); // pdf_dest_type
            g.mem[(i + 5) as usize].set_hh_b1(0); // pdf_dest_named_id: num
            g.mem[(i + 5) as usize].set_hh_rh(7); // pdf_dest_id
            g.mem[k as usize].set_hh_lh(1);
            g.mem[k as usize].set_hh_rh(0);
            g.obj_tab[1].int4 = i; // obj_dest_ptr
            g.pdf_dest_list = k;
            g.pdf_link_list = 0;
            g.pdf_annot_list = 0;
            let mut page = Page::new(StreamKind::Page, 0);
            g.dl_links(&mut page, 1000);
            assert_eq!(page.dests.len(), 1);
            page.dests.pop().unwrap()
        };
        let d = dest(&mut g, 0);
        assert_eq!((d.named, &d.name[..], d.kind), (false, &b"7"[..], 0));
        assert_eq!((d.rect, d.zoom), ([1000, 2000, 0, 0], 0x3c3c + 6), "xyz");
        assert_eq!(
            (dest(&mut g, 1).rect, dest(&mut g, 1).zoom),
            ([0; 4], 0),
            "fit"
        );
        assert_eq!(dest(&mut g, 2).rect, [0, 2000, 0, 0], "fith");
        assert_eq!(dest(&mut g, 3).rect, [1000, 0, 0, 0], "fitv");
        assert_eq!(dest(&mut g, 4).rect, [0; 4], "fitb");
        assert_eq!(dest(&mut g, 5).rect, [0, 2000, 0, 0], "fitbh");
        assert_eq!(dest(&mut g, 6).rect, [1000, 0, 0, 0], "fitbv");
        let r = dest(&mut g, 7);
        assert_eq!(
            (r.rect, r.zoom),
            ([1000, 2000, 0x5a5a + 3, 0x5a5a + 4], 0),
            "fitr"
        );
    }

    /// A `\pdfannot` whose dictionary is a link annotation (`/Subtype
    /// /Link`) is a link of the page, before the `\pdfstartlink`s as the
    /// page's `/Annots` lists them, with the node's rectangle (no margin)
    /// and its dictionary as the raw action, or its URI; other annotations
    /// are not links (#2589).
    #[test]
    fn a_pdfannot_link_is_a_link() {
        let mut g = Globals::new();
        if g.mem.len() < 2000 {
            g.mem.resize_len(2000);
        }
        if g.obj_tab.len() < 8 {
            g.obj_tab.resize_len(8);
        }
        // (one-word nodes, where `show_token_list` reads tokens)
        g.hi_mem_min = 1000;
        g.mem_end = 1999;
        // (the 256 one-character strings `print` takes a character for)
        g.str_ptr = 256;
        // A token list of `text`'s characters (category 12) at `at`.
        let toks = |g: &mut Globals, at: i32, text: &str| -> i32 {
            g.mem[at as usize].set_hh_lh(0); // the reference count
            let mut q = at;
            for (n, c) in text.bytes().enumerate() {
                let t = at + 1 + n as i32;
                g.mem[q as usize].set_hh_rh(t);
                g.mem[t as usize].set_hh_lh(12 * 256 + c as i32);
                q = t;
            }
            g.mem[q as usize].set_hh_rh(0);
            at
        };
        // Annotation `objnum` at node `i`, its data at `data`.
        let annot = |g: &mut Globals, objnum: usize, i: i32, data: i32| {
            for (w, v) in [(1, 100), (2, 2000), (3, 3000), (4, 1500)] {
                g.mem[(i + w) as usize].set_int(v * (objnum as i32));
            }
            g.mem[(i + 5) as usize].set_hh_lh(data); // pdf_annot_data
            g.obj_tab[objnum].int4 = i; // obj_annot_ptr
        };
        // The list of objects `objs` at nodes from `at`.
        let list = |g: &mut Globals, at: i32, objs: &[i32]| -> i32 {
            for (n, &o) in objs.iter().enumerate() {
                let k = at + n as i32;
                g.mem[k as usize].set_hh_lh(o);
                g.mem[k as usize].set_hh_rh(if n + 1 < objs.len() { k + 1 } else { 0 });
            }
            at
        };
        let ocg = toks(
            &mut g,
            1000,
            "/Subtype/Link /Border [0 0 0] /A <</S/SetOCGState /State [/Toggle 12 0 R]>>",
        );
        let text = toks(&mut g, 1200, "/Subtype/Text /Contents (a note)");
        let uri = toks(
            &mut g,
            1300,
            "/Subtype /Link /A <</S/URI/URI(http://x.org/)>>",
        );
        annot(&mut g, 1, 200, ocg);
        annot(&mut g, 2, 210, text);
        annot(&mut g, 3, 220, uri);
        g.pdf_annot_list = list(&mut g, 100, &[1, 2, 3]);
        // A \pdfstartlink goto page 7, after them.
        let (link, action) = (230, 240);
        for w in 1..5 {
            g.mem[(link + w) as usize].set_int(4000 + w);
        }
        g.mem[(link + 5) as usize].set_hh_rh(action); // pdf_link_action
        g.mem[action as usize].set_hh_b0(0); // page
        g.mem[action as usize].set_hh_b1(0);
        g.mem[action as usize].set_hh_rh(7);
        g.mem[(action + 1) as usize].set_hh_lh(0); // no file
        g.mem[(action + 2) as usize].set_hh_lh(0); // no spec
        g.obj_tab[4].int4 = link;
        g.pdf_link_list = list(&mut g, 110, &[4]);
        g.pdf_dest_list = 0;
        let mut page = Page::new(StreamKind::Page, 0);
        g.dl_links(&mut page, 1000);
        let got: Vec<_> = page
            .links
            .iter()
            .map(|l| {
                (
                    l.rect,
                    l.kind.clone(),
                    String::from_utf8_lossy(&l.data).into_owned(),
                )
            })
            .collect();
        assert_eq!(
            got,
            vec![
                (
                    [100, 2000, 3000, 1500],
                    LinkKind::Raw,
                    "/Subtype/Link /Border [0 0 0] /A <</S/SetOCGState /State [/Toggle 12 0 R]>>"
                        .to_string()
                ),
                (
                    [300, 6000, 9000, 4500],
                    LinkKind::Uri,
                    "http://x.org/".to_string()
                ),
                (
                    [4001, 4002, 4003, 4004],
                    LinkKind::GotoPage,
                    "7 ".to_string()
                ),
            ]
        );
        assert!(page.links.iter().all(|l| l.file.is_empty()));
        // Their borders (LINK_BORDERS): `/Border [0 0 0]` draws none; a
        // dictionary without `/Border`, `/BS` or `/C`, and a
        // `\pdfstartlink` without attr, the PDF's 1 bp solid black.
        let black = LinkBorder::of_annot(b"");
        assert_eq!((black.width, &black.color[..]), (1.0, &[0.0][..]));
        assert_eq!(
            page.link_borders,
            vec![LinkBorder::none(), black.clone(), black]
        );
        // \mag scales an annotation's rectangle as a link's.
        let mut page = Page::new(StreamKind::Page, 0);
        g.dl_links(&mut page, 2000);
        assert_eq!(page.links[0].rect, [200, 4000, 6000, 3000]);
    }

    #[test]
    fn locations_pack() {
        let l = loc_pack(1234567, 42);
        assert_eq!((loc_span(l), loc_col(l)), (1234567, 42));
        assert_eq!(
            uri_of(b"/Subtype/Link/A<</S/URI/URI(http://x.org/a\\(b\\))>>").unwrap(),
            b"http://x.org/a(b)"
        );
    }

    #[test]
    fn encodings() {
        let pfa = b"%!PS\n/Encoding 256 array\n0 1 255 {1 index exch /.notdef put} for\ndup 65 /A put\ndup 97 /a put\nreadonly def\ncurrentfile eexec\n";
        let e = builtin_encoding(pfa);
        assert_eq!(e[65], b"A");
        assert_eq!(e[97], b"a");
        assert_eq!(e[66], b".notdef");
        let std = builtin_encoding(b"/Encoding StandardEncoding def\n");
        assert_eq!(std[65], b"A");
        // No whitespace before the name, as in the Arphic gbsnu fonts.
        let tight = b"/Encoding 256 array\n 0 1 255 { 1 index exch /.notdef put} for\ndup 1/uni6301 put\ndup 0x41/A put\ndup 7 /uni6307 put\nreadonly def\n";
        let e = builtin_encoding(tight);
        assert_eq!(e[1], b"uni6301");
        assert_eq!(e[0x41], b"A");
        assert_eq!(e[7], b"uni6307");
        assert_eq!(e[2], b".notdef");
        let arr = builtin_encoding(b"/Encoding[/a/b /.notdef/c]readonly def\n");
        assert_eq!(&arr[..4], &[&b"a"[..], b"b", b".notdef", b"c"]);
        assert_eq!(arr[4], b".notdef");
        let fm = b"/FontMatrix [0.001 0 0 0.001 0 0]readonly def\ncurrentfile eexec";
        assert_eq!(
            font_matrix(fm, 167, 0).as_deref(),
            Some("0.001 0 0.000167 0.001 0 0")
        );
        assert_eq!(
            font_matrix(fm, 0, 850).as_deref(),
            Some("0.00085 0 0 0.001 0 0")
        );
    }

    /// A program's built-in encoding is worked out once and kept across
    /// restores (`restored` forgets the fonts' keys, not this).
    #[test]
    fn builtin_encodings_are_kept_by_program() {
        DL.with(|d| *d.borrow_mut() = Some(Box::new(State::new())));
        let pfa = b"/Encoding 256 array\ndup 65 /A put\nreadonly def\n";
        let other = b"/Encoding StandardEncoding def\n";
        let (sa, so) = (sha256(pfa), sha256(other));
        let a = builtin_encoding_of(pfa, &sa);
        assert_eq!(*a, builtin_encoding(pfa));
        forget_engine_state();
        assert!(Arc::ptr_eq(&a, &builtin_encoding_of(pfa, &sa)));
        let o = builtin_encoding_of(other, &so);
        assert_eq!(*o, builtin_encoding(other));
        assert!(!Arc::ptr_eq(&a, &o));
        DL.with(|d| *d.borrow_mut() = None);
    }

    /// A real font whose encoding writes `dup 1/uni6301 put`; skipped when
    /// the local TeX Live has no Arphic gbsnu fonts.
    #[test]
    fn builtin_encoding_of_arphic_gbsnu() {
        let Ok(out) = std::process::Command::new("kpsewhich")
            .arg("gbsnu63.pfb")
            .output()
        else {
            return;
        };
        let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let Ok(pfb) = std::fs::read(&path) else {
            return;
        };
        let e = builtin_encoding(&pfb);
        assert_eq!(e[1], b"uni6301");
        assert_eq!(e[2], b"uni6302");
        assert_eq!(e[7], b"uni6307");
        assert_eq!(e[0], b".notdef");
    }
}

/// A body packed in place reads back as the bytes it was made with, and
/// compares equal to them packed or not (lane MEMORY).
#[cfg(all(test, feature = "distribution"))]
mod body_tests {
    use super::*;

    fn pack(b: &Body) {
        let plain = b.plain().expect("plain");
        let z = crate::bundle::gz::gzip(&plain, 1);
        b.set_packed(z, body_digest(&plain));
    }

    /// A packed page is sent as its bytes, and a reader without a
    /// capability still gets it adapted (the INCOMPLETE flag of
    /// `form-state`), as a page that is not packed.
    #[test]
    fn a_packed_page_is_sent_unpacked_and_adapted() {
        use flashtex_display_list::page::{flags, Page, StreamKind};
        let mut p = Page::new(StreamKind::Page, 0);
        p.flags = flags::FORM_STATE;
        let bytes = p.encode();
        let body = Arc::new(Body::new(bytes.clone()));
        pack(&body);
        assert!(body.is_packed());
        let e = Emitted {
            form: false,
            index: 0,
            body,
            hash: [0; 32],
            fonts: vec![],
            images: vec![],
            forms: vec![],
            spans: vec![],
        };
        for (form_state, want) in [
            (true, flags::FORM_STATE),
            (false, flags::FORM_STATE | flags::INCOMPLETE),
        ] {
            let mut peer = Peer {
                form_state,
                ..Peer::default()
            };
            let mut sent = vec![];
            assert!(peer.send(&e, &mut |k, b| {
                sent.push((k, b.to_vec()));
                true
            }));
            let (k, got) = sent.pop().unwrap();
            assert_eq!(k, kind::PAGE);
            if form_state {
                assert_eq!(got, bytes);
            }
            assert_eq!(Page::decode(StreamKind::Page, &got).unwrap().flags, want);
        }
    }

    #[test]
    fn a_packed_body_reads_back_and_compares_by_its_bytes() {
        let bytes: Vec<u8> = (0..100_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let (a, b) = (Body::new(bytes.clone()), Body::new(bytes.clone()));
        let mut other = bytes.clone();
        other[50_000] ^= 1;
        let c = Body::new(other.clone());
        assert!(a.same(&b) && !a.same(&c));
        let plain_heap = a.heap_bytes();
        pack(&a);
        assert!(a.is_packed() && a.plain().is_none());
        assert!(a.heap_bytes() < plain_heap / 2);
        assert_eq!(*a.bytes(), bytes);
        assert_eq!(a.len(), bytes.len());
        assert!(a.same(&b) && b.same(&a) && !a.same(&c) && !c.same(&a));
        pack(&b);
        pack(&c);
        assert!(a.same(&b) && !a.same(&c));
        assert_eq!(*c.bytes(), other);
        // packing again changes nothing
        a.set_packed(vec![], [0; 32]);
        assert_eq!(*a.bytes(), bytes);
        assert!(!a.same(&Body::new(bytes[..10].to_vec())));
    }
}
