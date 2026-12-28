//! The system-dependent part of the XeTeX port: what web2c's `tex.ch`,
//! TeX Live's `xetexdir/xetex.ch`, `texmfmp.c` and `XeTeX_ext.c` supply.
//!
//! It holds
//!
//!   * Pascal's file model for the three kinds of file the generated code
//!     uses (`AlphaFile` is also XeTeX's `UFILE`, the Unicode input file);
//!   * the routines that open, close and name files (`a_open_in` ...,
//!     `u_open_in`, `dvi_open_out`), with kpathsea through the pdfTeX
//!     engine's resolver;
//!   * `input_ln`, which is `XeTeX_ext.c`'s `input_line`: a line of UTF-8,
//!     UTF-16 or bytes becomes Unicode scalars in `buffer`;
//!   * `init_terminal` (texmfmp.c's `topenin`: the command line, UTF-8
//!     decoded, is the first line);
//!   * the routines `changes/web2c-run.ch`, `changes/virtex.ch` and
//!     `changes/filenames.ch` declare, and the ways out of the program.
//!
//! The run's configuration (the command line and texmf.cnf) is the pdfTeX
//! engine's `flashtex_engine::system::configure`, read with `run()`.

use crate::generated::types::memory_word;
use crate::generated::Globals;
use flashtex_engine::resolver::Format;
pub use flashtex_engine::system::{
    invocation_name, run, setup_bound_var, texmf_var, texmf_yesno, Run, WEB2C_VERSION,
};
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::Path;

// ---------------------------------------------------------------------------
// XeTeX's input encodings (xetex.h)
// ---------------------------------------------------------------------------

/// `AUTO`: sniff the encoding when the file is opened.
pub const AUTO: i32 = 0;
pub const UTF8: i32 = 1;
pub const UTF16BE: i32 = 2;
pub const UTF16LE: i32 = 3;
pub const RAW: i32 = 4;
/// An ICU converter (`crate::ucnv`): the file's `icu`.
pub const ICUMAPPING: i32 = 5;

// ---------------------------------------------------------------------------
// Pascal text files, which are XeTeX's Unicode files when read
// ---------------------------------------------------------------------------

enum TextIn {
    Stdin,
    File(BufReader<TextSrc>),
    /// `\input|command` (texmfmp.c's `open_in_or_pipe`).
    Pipe(BufReader<std::process::ChildStdout>),
}

/// The bytes of a file read as text: the disk's, or those the read journal
/// has of it (`flashtex_engine::system::noted_text`, `served_text`), so that
/// a file saved in place while it is read is read as one text, the one the
/// next compile compares with.
enum TextSrc {
    Disk(File),
    Kept {
        data: std::sync::Arc<Vec<u8>>,
        pos: usize,
    },
}

impl TextSrc {
    fn kept(data: std::sync::Arc<Vec<u8>>) -> TextSrc {
        TextSrc::Kept { data, pos: 0 }
    }
}

impl Read for TextSrc {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        match self {
            TextSrc::Disk(f) => f.read(b),
            TextSrc::Kept { data, pos } => {
                let from = data.get(*pos..).unwrap_or(&[]);
                let n = from.len().min(b.len());
                b[..n].copy_from_slice(&from[..n]);
                *pos += n;
                Ok(n)
            }
        }
    }
}

impl std::io::Seek for TextSrc {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        match self {
            TextSrc::Disk(f) => f.seek(to),
            TextSrc::Kept { data, pos } => {
                let mut c = std::io::Cursor::new(&data[..]);
                c.set_position(*pos as u64);
                let at = c.seek(to)?;
                *pos = at as usize;
                Ok(at)
            }
        }
    }
}

/// A file's ICU converter (`UFILE.conversionData`): [`crate::ucnv`]'s,
/// which resolves every name through ICU's alias table and has the
/// Unicode converters and every table of ICU's data, single- and
/// multi-byte; or, for a name that ICU opens and [`crate::ucnv`] does not
/// port, one of [`crate::icu_cnv`]'s ISO-2022 converters (its multi-byte
/// ones are names [`crate::ucnv`] opens itself).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputCnv {
    Ucnv(crate::ucnv::Converter),
    Cnv(crate::icu_cnv::Cnv),
}

/// The bit of [`InputCnv::to_id`] that marks a [`crate::icu_cnv`] converter
/// ([`crate::ucnv::Converter::to_id`] stays below it).
const ICU_CNV_ID: i32 = 1 << 30;

impl InputCnv {
    /// `ucnv_open(name)`: the converter, or ICU's error code.
    pub fn open(name: &[u8]) -> Result<InputCnv, i32> {
        match crate::ucnv::open(name) {
            crate::ucnv::Opened::Converter(c) => Ok(InputCnv::Ucnv(c)),
            crate::ucnv::Opened::Failed(e) => Err(e),
            crate::ucnv::Opened::Unported => match crate::icu_cnv::open(name) {
                Some(c @ (crate::icu_cnv::Cnv::Mbcs(_) | crate::icu_cnv::Cnv::Iso2022(_))) => {
                    Ok(InputCnv::Cnv(c))
                }
                _ => Err(crate::ucnv::U_FILE_ACCESS_ERROR),
            },
        }
    }

    /// The converter as one number, for a checkpoint (`FileSnap`).
    pub fn to_id(self) -> i32 {
        match self {
            InputCnv::Ucnv(c) => c.to_id(),
            InputCnv::Cnv(c) => ICU_CNV_ID | c.id(),
        }
    }

    /// The converter [`InputCnv::to_id`] gave `id`.
    pub fn from_id(id: i32) -> Option<InputCnv> {
        if id < 0 {
            None
        } else if id & ICU_CNV_ID != 0 {
            crate::icu_cnv::Cnv::from_id(id & !ICU_CNV_ID).map(InputCnv::Cnv)
        } else {
            crate::ucnv::Converter::from_id(id).map(InputCnv::Ucnv)
        }
    }
}

/// `packed file of char`, and XeTeX's `unicode_file` (a `UFILE`): text
/// written byte by byte, or read a line at a time by `input_ln` in the
/// file's encoding.
pub struct AlphaFile {
    /// Pascal's buffer variable `f^` (only the debugging code reads it).
    pub buf: u8,
    input: Option<TextIn>,
    output: Option<BufWriter<Box<dyn Write + Send>>>,
    /// The command of a pipe, waited for when the file is closed.
    child: Option<std::process::Child>,
    to_stdout: bool,
    /// Pascal's `erstat`: 0 means the last open succeeded.
    err: i32,
    /// The path opened.
    path: Option<String>,
    /// `UFILE.encodingMode`.
    pub encoding_mode: i32,
    /// `UFILE.conversionData`: the ICU converter of `ICUMAPPING`.
    cnv: Option<InputCnv>,
    /// `UFILE.savedChar`: a UTF-16 low half read too early, or -1.
    saved_char: i32,
    /// `UFILE.skipNextLF`: the last line ended with a CR.
    skip_next_lf: bool,
    /// C's `ungetc`: one byte pushed back.
    pushback: Option<u8>,
    /// Bytes a multi-byte converter read and gives back, read before
    /// `pushback` and the file (always empty between lines: a line is
    /// read to its end).
    ahead: std::collections::VecDeque<u8>,
    /// The characters of the line an ISO-2022 converter read, and the LF or
    /// CR that ended it (always empty between lines).
    decoded: std::collections::VecDeque<i32>,
    /// The end of the file was seen (Pascal's `eof`).
    at_eof: bool,
    /// The terminal of a resident engine (`crate::resident`): what is
    /// written goes here instead of to the standard output.
    captured: Option<Vec<u8>>,
}

impl Default for AlphaFile {
    fn default() -> AlphaFile {
        AlphaFile {
            buf: b' ',
            input: None,
            output: None,
            child: None,
            to_stdout: false,
            err: 0,
            path: None,
            encoding_mode: UTF8,
            cnv: None,
            saved_char: -1,
            skip_next_lf: false,
            pushback: None,
            ahead: std::collections::VecDeque::new(),
            decoded: std::collections::VecDeque::new(),
            at_eof: true,
            captured: None,
        }
    }
}

impl AlphaFile {
    /// A terminal whose output is kept (a resident engine's, `rewrite_char`
    /// keeps it so).
    pub fn captured_terminal() -> AlphaFile {
        AlphaFile {
            captured: Some(Vec::new()),
            err: 0,
            ..AlphaFile::default()
        }
    }

    /// What a captured terminal holds, emptied.
    pub fn take_captured(&mut self) -> Vec<u8> {
        self.captured
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    /// What a captured terminal holds.
    pub fn captured_bytes(&self) -> &[u8] {
        self.captured.as_deref().unwrap_or(&[])
    }

    /// A captured terminal holding `bytes` (a restored checkpoint's).
    pub fn set_captured(&mut self, bytes: Vec<u8>) {
        if self.captured.is_some() {
            self.captured = Some(bytes);
        }
    }

    /// An input file that is at its end (a resident engine's terminal:
    /// nothing can be typed).
    pub fn empty_input() -> AlphaFile {
        AlphaFile {
            encoding_mode: UTF8,
            ..AlphaFile::default()
        }
    }

    fn put_byte(&mut self, b: u8) {
        if let Some(c) = self.captured.as_mut() {
            c.push(b);
        } else if self.to_stdout {
            let _ = std::io::stdout().write_all(&[b]);
        } else if let Some(w) = self.output.as_mut() {
            let _ = w.write_all(&[b]);
        }
    }

    /// C's `getc`: the next byte, or -1 at the end of the file.
    fn getc(&mut self) -> i32 {
        if let Some(b) = self.ahead.pop_front() {
            return b as i32;
        }
        if let Some(b) = self.pushback.take() {
            return b as i32;
        }
        let mut one = [0u8; 1];
        let r = match self.input.as_mut() {
            Some(TextIn::Stdin) => std::io::stdin().lock().read(&mut one),
            Some(TextIn::File(r)) => r.read(&mut one),
            Some(TextIn::Pipe(r)) => r.read(&mut one),
            None => Ok(0),
        };
        match r {
            Ok(1) => one[0] as i32,
            _ => {
                self.at_eof = true;
                -1
            }
        }
    }

    /// C's `ungetc`.
    fn ungetc(&mut self, c: i32) {
        if c >= 0 {
            self.pushback = Some(c as u8);
            self.at_eof = false;
        }
    }

    /// `rewind`: back to the first byte of a file.
    fn rewind(&mut self) {
        use std::io::Seek;
        self.pushback = None;
        self.ahead.clear();
        self.decoded.clear();
        if let Some(TextIn::File(r)) = self.input.as_mut() {
            let _ = r.seek(std::io::SeekFrom::Start(0));
            self.at_eof = false;
        }
    }
}

/// `packed file of eight_bits`.
#[derive(Default)]
pub struct ByteFile {
    pub buf: i32,
    input: Option<BufReader<File>>,
    output: Option<BufWriter<File>>,
    at_eof: bool,
    err: i32,
    path: Option<String>,
    /// Bytes written, for `dvi_close`'s error report.
    written: u64,
    /// The DVI file in PDF mode: written to memory, read page by page by
    /// the output (`crate::out`), never to a file.
    pub mem: Option<MemSink>,
}

/// Bytes written to a [`ByteFile`] in memory: those at absolute positions
/// `base..` that the reader has not consumed.
#[derive(Clone, Debug, Default)]
pub struct MemSink {
    pub buf: Vec<u8>,
    /// The absolute position of `buf[0]`.
    pub base: u64,
    /// Bytes written in all.
    pub written: u64,
    /// Bytes before this position were consumed: they are dropped when
    /// they arrive.
    pub skip_until: u64,
}

impl MemSink {
    fn write(&mut self, v: u8) {
        if self.written >= self.skip_until {
            if self.buf.is_empty() {
                self.base = self.written;
            }
            self.buf.push(v);
        }
        self.written += 1;
    }

    /// Everything before absolute position `end` has been read.
    pub fn consumed(&mut self, end: u64) {
        self.buf.clear();
        self.skip_until = end;
        self.base = self.written.max(end);
    }
}

/// `file of memory_word`.
#[derive(Default)]
pub struct WordFile {
    pub buf: memory_word,
    /// A file being read (the format), whole in memory: `get_word` is
    /// called once per word of a 27 MB `xelatex.fmt`, and a slice index is
    /// what a word costs then, where a buffered reader's `read_exact` costs
    /// several times that.
    input: Option<WordIn>,
    output: Option<BufWriter<File>>,
    at_eof: bool,
    err: i32,
    path: Option<String>,
}

/// A word file's bytes and the position of the next word.
struct WordIn {
    data: Vec<u8>,
    pos: usize,
}

// ---------------------------------------------------------------------------
// The Pascal built-ins the generated code calls
// ---------------------------------------------------------------------------

pub trait PasFile {
    fn erstat(&self) -> i32;
    fn at_eof(&self) -> bool;
    fn flush(&mut self);
    fn close(&mut self);
}

impl PasFile for AlphaFile {
    fn erstat(&self) -> i32 {
        self.err
    }
    fn at_eof(&self) -> bool {
        self.at_eof
    }
    fn flush(&mut self) {
        if self.captured.is_some() {
        } else if self.to_stdout {
            let _ = std::io::stdout().flush();
        } else if let Some(w) = self.output.as_mut() {
            let _ = w.flush();
        }
    }
    fn close(&mut self) {
        self.flush();
        if self.output.take().is_some() {
            // (what it holds is the run's: `system::output_opening` keeps
            // no other program's bytes)
            if let Some(p) = &self.path {
                flashtex_engine::system::stamp_output(p);
            }
        }
        self.input = None;
        self.path = None;
        self.at_eof = true;
        if let Some(mut c) = self.child.take() {
            let _ = c.wait();
            flashtex_engine::system::pipe_waited(&c);
        }
    }
}
impl PasFile for ByteFile {
    fn erstat(&self) -> i32 {
        self.err
    }
    fn at_eof(&self) -> bool {
        self.at_eof
    }
    fn flush(&mut self) {
        if let Some(w) = self.output.as_mut() {
            let _ = w.flush();
        }
    }
    fn close(&mut self) {
        self.flush();
        self.output = None;
        self.input = None;
    }
}
impl PasFile for WordFile {
    fn erstat(&self) -> i32 {
        self.err
    }
    fn at_eof(&self) -> bool {
        self.at_eof
    }
    fn flush(&mut self) {
        if let Some(w) = self.output.as_mut() {
            let _ = w.flush();
        }
    }
    fn close(&mut self) {
        self.flush();
        self.output = None;
        self.input = None;
    }
}

pub fn erstat<F: PasFile>(f: &F) -> i32 {
    f.erstat()
}
pub fn eof<F: PasFile>(f: &F) -> bool {
    f.at_eof()
}
pub fn close<F: PasFile>(f: &mut F) {
    f.close();
}
pub fn break_out<F: PasFile>(f: &mut F) {
    f.flush();
}
pub fn break_in(_f: &mut AlphaFile, _discard: bool) {}

pub fn get_byte(f: &mut ByteFile) {
    let mut b = [0u8; 1];
    match f.input.as_mut().map(|r| r.read_exact(&mut b)) {
        Some(Ok(())) => f.buf = b[0] as i32,
        _ => {
            f.at_eof = true;
            f.buf = 0;
        }
    }
}
pub fn put_byte(f: &mut ByteFile) {
    let v = f.buf;
    write_byte(f, v);
}
pub fn write_byte(f: &mut ByteFile, v: i32) {
    if let Some(m) = f.mem.as_mut() {
        m.write(v as u8);
        f.written += 1;
        return;
    }
    if let Some(w) = f.output.as_mut() {
        if w.write_all(&[v as u8]).is_ok() {
            f.written += 1;
        }
    }
}
pub fn read_byte(f: &mut ByteFile) -> i32 {
    get_byte(f);
    f.buf
}

/// Pascal's `get`: the next word, or the end of the file (a part word at
/// the end is the end, as `read_exact` makes it).
#[inline]
pub fn get_word(f: &mut WordFile) {
    if let Some(w) = f.input.as_mut() {
        if let Some(b) = w.data.get(w.pos..w.pos + 8) {
            w.pos += 8;
            let b: [u8; 8] = b.try_into().expect("8 bytes");
            f.buf = memory_word::from_bits(u64::from_le_bytes(b));
            return;
        }
    }
    f.at_eof = true;
    f.buf = memory_word::default();
}
pub fn put_word(f: &mut WordFile) {
    let v = f.buf;
    write_word(f, v);
}
pub fn write_word(f: &mut WordFile, v: memory_word) {
    if let Some(w) = f.output.as_mut() {
        let _ = w.write_all(&v.to_bits().to_le_bytes());
    }
}
pub fn read_word(f: &mut WordFile) -> memory_word {
    get_word(f);
    f.buf
}

pub fn wr_char(f: &mut AlphaFile, c: u8) {
    f.put_byte(c);
}
pub fn wr_str(f: &mut AlphaFile, s: &str) {
    for b in s.bytes() {
        f.put_byte(b);
    }
}
pub fn wr_ln(f: &mut AlphaFile) {
    f.put_byte(b'\n');
    if f.to_stdout {
        f.flush();
    }
}
pub fn wr_bool(f: &mut AlphaFile, v: bool) {
    wr_str(f, if v { "TRUE" } else { "FALSE" });
}
pub fn wr_int(f: &mut AlphaFile, v: i32, width: i32) {
    let s = v.to_string();
    for _ in s.len() as i32..width {
        f.put_byte(b' ');
    }
    wr_str(f, &s);
}
pub fn wr_real(f: &mut AlphaFile, v: f64, width: i32) {
    let s = format!("{v}");
    for _ in s.len() as i32..width {
        f.put_byte(b' ');
    }
    wr_str(f, &s);
}

/// Assign a Pascal string to a `packed array [1..n] of char`, blank-padded.
pub fn copy_str<const N: usize>(dst: &mut [u8; N], s: &str) {
    dst.fill(b' ');
    for (i, b) in s.bytes().take(N).enumerate() {
        dst[i] = b;
    }
}

/// Pascal's `round` as web2c compiles it (`zround`: add 0.5 and truncate,
/// clamped); the pdfTeX engine's `pas_round` explains why.
pub fn pas_round(r: f64) -> i32 {
    if r > 2147483647.0 {
        2147483647
    } else if r < -2147483647.0 {
        -2147483647
    } else if r >= 0.0 {
        (r + 0.5) as i32
    } else {
        (r - 0.5) as i32
    }
}

/// `t_open_out` — `rewrite(term_out,'TTY:','/O')`. A captured terminal (a
/// resident engine's, [`AlphaFile::captured_terminal`]) stays captured.
pub fn rewrite_char(f: &mut AlphaFile, _name: &str, _mode: &str) {
    let captured = f.captured.take();
    *f = AlphaFile::default();
    f.to_stdout = captured.is_none();
    f.captured = captured;
    f.err = 0;
}

/// What a checkpoint visits in each file global (the generated
/// `Globals::visit_files`; `crate::ckpt`).
pub trait FileVisit {
    fn alpha(&mut self, f: &mut AlphaFile);
    fn byte(&mut self, f: &mut ByteFile);
    fn word(&mut self, f: &mut WordFile);
}

// ---------------------------------------------------------------------------
// File globals at a checkpoint (`crate::ckpt`)
// ---------------------------------------------------------------------------

/// Where a file global's stream stands at a checkpoint.
#[derive(Clone, Debug)]
pub enum Stream {
    None,
    /// A resident engine's captured terminal (its bytes are the
    /// checkpoint's record's).
    Terminal,
    /// Reading `path`; `offset` is the next byte not read.
    In {
        path: String,
        offset: u64,
    },
    /// Writing `path`, which held `len` bytes (flushed) at the checkpoint.
    /// With `prefix` (S₀'s), they are kept: a restore writes them back
    /// where the file differs. Without (a page checkpoint's), the restore
    /// cuts the file to `len`, its owner having checked that the file is
    /// as the run that made the checkpoint left it (`crate::ckpt`).
    Out {
        path: String,
        len: u64,
        prefix: Option<std::sync::Arc<Vec<u8>>>,
    },
    /// The DVI file in PDF mode: the bytes in memory.
    Mem(MemSink),
}

/// A file global at a checkpoint: its stream and its Pascal and `UFILE`
/// state.
#[derive(Clone, Debug)]
pub struct FileSnap {
    pub stream: Stream,
    buf: i32,
    word: Option<u64>,
    err: i32,
    at_eof: bool,
    encoding_mode: i32,
    /// The ICU converter ([`InputCnv::to_id`]), or -1.
    cnv: i32,
    saved_char: i32,
    skip_next_lf: bool,
    pushback: Option<u8>,
    written: u64,
    /// A DVI file in memory: the PDF file's name it stands for.
    path: Option<String>,
}

impl FileSnap {
    fn new(stream: Stream) -> FileSnap {
        FileSnap {
            stream,
            buf: 0,
            word: None,
            err: 0,
            at_eof: true,
            encoding_mode: UTF8,
            cnv: -1,
            saved_char: -1,
            skip_next_lf: false,
            pushback: None,
            written: 0,
            path: None,
        }
    }
}

/// An output stream at a checkpoint (after its writer was flushed): the
/// file's length, and with `keep`, its bytes.
fn out_stream(path: String, keep: bool) -> Result<Stream, String> {
    let e = |x: std::io::Error| format!("{path}: {x}");
    if keep {
        let d = std::fs::read(&path).map_err(e)?;
        Ok(Stream::Out {
            len: d.len() as u64,
            prefix: Some(std::sync::Arc::new(d)),
            path,
        })
    } else {
        let len = std::fs::metadata(&path).map_err(e)?.len();
        Ok(Stream::Out {
            path,
            len,
            prefix: None,
        })
    }
}

/// `path` opened for writing after its first `len` bytes: with `prefix`,
/// those are put back where they differ (a later run may have rewritten the
/// file); without, the file must hold at least `len` bytes, which are kept.
fn reopen_out(path: &str, len: u64, prefix: Option<&[u8]>) -> Result<File, String> {
    use std::io::{Seek, SeekFrom};
    let e = |x: std::io::Error| format!("{path}: {x}");
    match prefix {
        Some(prefix) => {
            if std::fs::read(path)
                .ok()
                .as_deref()
                .map(|d| d.get(..prefix.len()))
                != Some(Some(prefix))
            {
                std::fs::write(path, prefix).map_err(e)?;
            }
        }
        None => {
            let now = std::fs::metadata(path).map_err(e)?.len();
            if now < len {
                return Err(format!("{path} is shorter than the {len} bytes written"));
            }
        }
    }
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(e)?;
    f.set_len(len).map_err(e)?;
    f.seek(SeekFrom::Start(len)).map_err(e)?;
    Ok(f)
}

/// Text file `path` read on from `offset`, as the run's owner compared it
/// ([`TextSrc`]) or from the disk.
fn reopen_text(path: &str, offset: u64) -> Result<BufReader<TextSrc>, String> {
    match flashtex_engine::system::served_text(path) {
        Some(data) => Ok(BufReader::new(TextSrc::Kept {
            data,
            pos: offset as usize,
        })),
        None => reopen_in(path, offset).map(|r| BufReader::new(TextSrc::Disk(r.into_inner()))),
    }
}

/// `path` opened for reading at `offset`.
fn reopen_in(path: &str, offset: u64) -> Result<BufReader<File>, String> {
    use std::io::{Seek, SeekFrom};
    let e = |x: std::io::Error| format!("{path}: {x}");
    let mut f = File::open(path).map_err(e)?;
    f.seek(SeekFrom::Start(offset)).map_err(e)?;
    Ok(BufReader::new(f))
}

impl AlphaFile {
    /// The file at a checkpoint: output flushed first (`keep`: its bytes
    /// kept, `Stream::Out`). A pipe (`\input|command`) or the process's
    /// standard input cannot be one.
    pub fn snapshot(&mut self, keep: bool) -> Result<FileSnap, String> {
        use std::io::Seek;
        let stream = if self.captured.is_some() {
            Stream::Terminal
        } else if let Some(w) = self.output.as_mut() {
            let path = self.path.clone().ok_or("an output file without a name")?;
            w.flush().map_err(|e| format!("{path}: {e}"))?;
            out_stream(path, keep)?
        } else {
            match self.input.as_mut() {
                None => Stream::None,
                Some(TextIn::File(r)) => {
                    let path = self.path.clone().ok_or("an input file without a name")?;
                    let offset = r.stream_position().map_err(|e| format!("{path}: {e}"))?;
                    Stream::In { path, offset }
                }
                Some(TextIn::Pipe(_)) => return Err("a pipe is open (\\input|...)".into()),
                Some(TextIn::Stdin) => return Err("the terminal is read".into()),
            }
        };
        if self.to_stdout {
            return Err("the terminal is the process's standard output".into());
        }
        if !self.ahead.is_empty() || !self.decoded.is_empty() {
            return Err("a multi-byte sequence is half read".into());
        }
        let mut s = FileSnap::new(stream);
        s.buf = self.buf as i32;
        s.err = self.err;
        s.at_eof = self.at_eof;
        s.encoding_mode = self.encoding_mode;
        s.cnv = self.cnv.map_or(-1, InputCnv::to_id);
        s.saved_char = self.saved_char;
        s.skip_next_lf = self.skip_next_lf;
        s.pushback = self.pushback;
        Ok(s)
    }

    /// Put the file back as `s` recorded it. A captured terminal keeps what
    /// it holds (the checkpoint's owner sets it).
    pub fn restore(&mut self, s: &FileSnap) -> Result<(), String> {
        let captured = self.captured.take();
        *self = AlphaFile::default();
        match &s.stream {
            Stream::None | Stream::Mem(_) => {}
            Stream::Terminal => self.captured = captured.or_else(|| Some(Vec::new())),
            Stream::In { path, offset } => {
                self.input = Some(TextIn::File(reopen_text(path, *offset)?));
                self.path = Some(path.clone());
            }
            Stream::Out { path, len, prefix } => {
                let f = reopen_out(path, *len, prefix.as_deref().map(|p| &p[..]))?;
                self.output = Some(BufWriter::new(Box::new(f)));
                self.path = Some(path.clone());
            }
        }
        self.buf = s.buf as u8;
        self.err = s.err;
        self.at_eof = s.at_eof;
        self.encoding_mode = s.encoding_mode;
        self.cnv = InputCnv::from_id(s.cnv);
        self.saved_char = s.saved_char;
        self.skip_next_lf = s.skip_next_lf;
        self.pushback = s.pushback;
        Ok(())
    }
}

// A persisted S₀ (`crate::s0file`) keeps the record's streams.
flashtex_engine::codec_struct!(MemSink {
    buf,
    base,
    written,
    skip_until
});

impl flashtex_engine::persist::Codec for Stream {
    fn enc(&self, w: &mut Vec<u8>) {
        match self {
            Stream::None => 0u8.enc(w),
            Stream::Terminal => 1u8.enc(w),
            Stream::In { path, offset } => {
                2u8.enc(w);
                path.enc(w);
                offset.enc(w);
            }
            Stream::Out { path, len, prefix } => {
                3u8.enc(w);
                path.enc(w);
                len.enc(w);
                prefix.as_ref().map(|p| p.to_vec()).enc(w);
            }
            Stream::Mem(m) => {
                4u8.enc(w);
                m.enc(w);
            }
        }
    }
    fn dec(r: &mut flashtex_engine::persist::Reader) -> Result<Self, String> {
        Ok(match u8::dec(r)? {
            0 => Stream::None,
            1 => Stream::Terminal,
            2 => Stream::In {
                path: String::dec(r)?,
                offset: u64::dec(r)?,
            },
            3 => Stream::Out {
                path: String::dec(r)?,
                len: u64::dec(r)?,
                prefix: Option::<Vec<u8>>::dec(r)?.map(std::sync::Arc::new),
            },
            4 => Stream::Mem(MemSink::dec(r)?),
            t => return Err(format!("bad stream {t}")),
        })
    }
}

flashtex_engine::codec_struct!(FileSnap {
    stream,
    buf,
    word,
    err,
    at_eof,
    encoding_mode,
    cnv,
    saved_char,
    skip_next_lf,
    pushback,
    written,
    path
});

impl FileSnap {
    /// Whether this file global is as `o` is but for its stream's place
    /// (the convergence test, `crate::conv`, compares the streams). A
    /// closed file's name (`path`, kept from its last open) is not read.
    pub fn alike_but_stream(&self, o: &FileSnap) -> bool {
        // A closed file: `u_open_in` (and the byte files' opens) set `err`,
        // `at_eof`, the encoding and the first byte again; what it leaves
        // is compared.
        if matches!((&self.stream, &o.stream), (Stream::None, Stream::None)) {
            return (self.saved_char, self.skip_next_lf, self.pushback)
                == (o.saved_char, o.skip_next_lf, o.pushback);
        }
        (
            self.buf,
            self.word,
            self.err,
            self.at_eof,
            self.encoding_mode,
            self.cnv,
            self.saved_char,
            self.skip_next_lf,
            self.pushback,
        ) == (
            o.buf,
            o.word,
            o.err,
            o.at_eof,
            o.encoding_mode,
            o.cnv,
            o.saved_char,
            o.skip_next_lf,
            o.pushback,
        ) && (!matches!(self.stream, Stream::Mem(_)) || self.path == o.path)
    }
}

impl ByteFile {
    /// The file at a checkpoint (output flushed first; `keep`: its bytes
    /// kept).
    pub fn snapshot(&mut self, keep: bool) -> Result<FileSnap, String> {
        use std::io::Seek;
        let stream = if let Some(m) = self.mem.as_ref() {
            Stream::Mem(m.clone())
        } else if let Some(w) = self.output.as_mut() {
            let path = self.path.clone().ok_or("an output file without a name")?;
            w.flush().map_err(|e| format!("{path}: {e}"))?;
            out_stream(path, keep)?
        } else if let Some(r) = self.input.as_mut() {
            let path = self.path.clone().ok_or("an input file without a name")?;
            let offset = r.stream_position().map_err(|e| format!("{path}: {e}"))?;
            Stream::In { path, offset }
        } else {
            Stream::None
        };
        let mut s = FileSnap::new(stream);
        s.buf = self.buf;
        s.err = self.err;
        s.at_eof = self.at_eof;
        s.written = self.written;
        s.path = self.path.clone();
        Ok(s)
    }

    pub fn restore(&mut self, s: &FileSnap) -> Result<(), String> {
        *self = ByteFile::default();
        match &s.stream {
            Stream::None | Stream::Terminal => {}
            Stream::Mem(m) => self.mem = Some(m.clone()),
            Stream::In { path, offset } => {
                self.input = Some(reopen_in(path, *offset)?);
                self.path = Some(path.clone());
            }
            Stream::Out { path, len, prefix } => {
                let f = reopen_out(path, *len, prefix.as_deref().map(|p| &p[..]))?;
                self.output = Some(BufWriter::new(f));
                self.path = Some(path.clone());
            }
        }
        if let Stream::Mem(_) = &s.stream {
            // (`dvi_open_out` names the PDF file the memory sink stands for)
            self.path = s.path.clone();
        }
        self.buf = s.buf;
        self.err = s.err;
        self.at_eof = s.at_eof;
        self.written = s.written;
        Ok(())
    }
}

impl WordFile {
    /// The file at a checkpoint: none is open between commands but while a
    /// format is loaded or dumped.
    pub fn snapshot(&mut self, _keep: bool) -> Result<FileSnap, String> {
        if self.input.is_some() || self.output.is_some() {
            return Err("a format file is open".into());
        }
        let mut s = FileSnap::new(Stream::None);
        s.word = Some(self.buf.to_bits());
        s.err = self.err;
        s.at_eof = self.at_eof;
        Ok(s)
    }

    pub fn restore(&mut self, s: &FileSnap) -> Result<(), String> {
        *self = WordFile::default();
        if let Some(w) = s.word {
            self.buf = memory_word::from_bits(w);
        }
        self.err = s.err;
        self.at_eof = s.at_eof;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// The run
// ---------------------------------------------------------------------------

/// The command line after the options, the first line of input
/// (`Host::first_line`).
pub fn set_first_line(g: &mut Globals, line: Vec<u8>) {
    g.host.first_line = Some(line);
}

/// `-no-pdf`: write the `.xdv` file and run no output driver. Phases S0-S1
/// always write XDV (a driver is phase S2), so this is the default.
pub fn set_no_pdf(g: &mut Globals, on: bool) {
    g.host.no_pdf.0 = on;
}

/// XeTeX's `BANNER` (xetexextra.h), the same text as xetex.web's banner.
pub const BANNER: &str = "This is XeTeX, Version 3.141592653-2.6-0.999998";

/// `-help`: texmfmp-help.h's XETEXHELP as TeX Live 2026's `xetex --help`
/// prints it, as the pdfTeX engine's `HELP` is pdfTeX's: without the options
/// this engine refuses, which its last line names instead of the address
/// for bug reports.
pub const HELP: &str = r#"Usage: xetex [OPTION]... [TEXNAME[.tex]] [COMMANDS]
   or: xetex [OPTION]... \FIRST-LINE
   or: xetex [OPTION]... &FMT ARGS
  Run XeTeX on TEXNAME, usually creating TEXNAME.pdf.
  Any remaining COMMANDS are processed as XeTeX input, after TEXNAME is read.
  If the first line of TEXNAME is %&FMT, and FMT is an existing .fmt file,
  use it.  Else use `NAME.fmt', where NAME is the program invocation name,
  most commonly `xetex'.

  Alternatively, if the first non-option argument begins with a backslash,
  interpret all non-option arguments as a line of XeTeX input.

  Alternatively, if the first non-option argument begins with a &, the
  next word is taken as the FMT to read, overriding all else.  Any
  remaining arguments are processed as above.

  If no arguments or options are specified, prompt for input.

-cnf-line=STRING        parse STRING as a configuration file line
-etex                   enable e-TeX extensions
[-no]-file-line-error   disable/enable file:line:error style messages
-fmt=FMTNAME            use FMTNAME instead of program name or a %& line
-halt-on-error          stop processing at the first error
-ini                    be xeinitex, for dumping formats; this is implicitly
                          true if the program name is `xeinitex'
-interaction=STRING     set interaction mode (STRING=batchmode/nonstopmode/
                          scrollmode/errorstopmode)
-jobname=STRING         set the job name to STRING
-output-comment=STRING  use STRING for XDV file comment instead of date
-output-directory=DIR   use existing DIR as the directory to write files in
-output-driver=CMD      use CMD as the XDV-to-PDF driver instead of xdvipdfmx
-no-pdf                 generate XDV (extended DVI) output rather than PDF
[-no]-parse-first-line  disable/enable parsing of first line of input file
-papersize=STRING       set PDF media size to STRING
-progname=STRING        set program (and fmt) name to STRING
-recorder               enable filename recorder
[-no]-shell-escape      disable/enable \write18{SHELL COMMAND}
-shell-restricted       enable restricted \write18
-synctex=NUMBER         generate SyncTeX data for previewers according to
                          bits of NUMBER (`man synctex' for details)
-translate-file=TCXNAME (ignored)
-8bit                   make all characters printable, don't use ^^X sequences
-help                   display this help and exit
-version                output version information and exit

Not implemented by this engine yet: -kpathsea-debug, -mktex, -no-mktex,
-mltex, -src-specials.
"#;

/// XeTeX's command line for the pdfTeX engine's parser
/// (`flashtex_engine::cli::parse_as`): texmfmp.c's `long_options[]` for
/// XeTeX lack pdfTeX's `-draftmode`, `-enc`, `-ipc`, `-ipc-start` and
/// `-output-format` (getopt calls them unrecognized) and have `-no-pdf`,
/// `-output-driver` and `-papersize` (xetexextra.c; `crate::driver` reads
/// them); `-help` and `-version` are XeTeX's.
pub const CLI: flashtex_engine::cli::Program = flashtex_engine::cli::Program {
    without: &["draftmode", "enc", "ipc", "ipc-start", "output-format"],
    with: &[("no-pdf", 0), ("output-driver", 1), ("papersize", 1)],
    quote_jobname: false,
    help: HELP,
    version: version_text,
};

/// `-version`.
pub fn version_text() -> String {
    "XeTeX 3.141592653-2.6-0.999998 (FlashTeX XeTeX port, phase S0)\n\
     FlashTeX's XeTeX port is a translation of XeTeX 0.999998's xetex.web\n\
     (TeX Live 2026) by tools/web2rust, with kpathsea from TeX Live.\n\
     Copyright 2026 SIL International, Jonathan Kew and Khaled Hosny.\n\
     There is NO warranty.  Redistribution of this software is\n\
     covered by the terms of the GNU General Public License,\n\
     version 2 or (at your option) any later version.\n"
        .to_string()
}

/// The program's end (tex.ch's `do_final_end`): the exit status says
/// whether there was an error.
pub fn final_end(g: &mut Globals) -> ! {
    g.ready_already = 0;
    let code = if g.history > 1 { 1 } else { 0 };
    exit_process(g, code)
}

/// C's `exit(code)`: every stdio stream is flushed first. A resident
/// engine's run (`crate::resident`) returns to its host instead: it unwinds
/// with [`crate::resident::EngineExit`] (`resume_unwind` calls no panic
/// hook, so nothing is printed).
pub fn exit_process(g: &mut Globals, code: i32) -> ! {
    #[cfg(unix)]
    crate::host::spare::hints(g);
    if g.host.resident.is_none() {
        let _ = std::io::stdout().flush();
    }
    g.log_file.flush();
    for f in g.write_file.iter_mut() {
        f.flush();
    }
    g.dvi_file.flush();
    flashtex_engine::system::settle_missfont();
    if g.host.resident.is_some() {
        std::panic::resume_unwind(Box::new(crate::resident::EngineExit(code)));
    }
    crate::passreport::finish(g);
    std::process::exit(code)
}

/// `goto end_of_TEX` (tex.web §1332's `final_cleanup` path): close the files
/// and stop.
#[allow(non_snake_case)]
pub fn end_of_TEX(g: &mut Globals) -> ! {
    if !std::mem::replace(&mut g.host.terminating, true) {
        g.close_files_and_terminate();
    }
    final_end(g)
}

/// The string pool web2rust wrote for xetex.web (`xetex.pool`), compiled
/// in: TeX Live's xetex carries its pool too (`tex-binpool.ch`).
const POOL: &str = include_str!("../xetex.pool");

/// The decoding of a UTF-8 byte sequence's first byte: how many bytes follow
/// it (ConvertUTF.c's `bytesFromUTF8`, which XeTeX_ext.c uses).
fn bytes_from_utf8(b: u32) -> u32 {
    match b {
        0x00..=0xBF => 0,
        0xC0..=0xDF => 1,
        0xE0..=0xEF => 2,
        0xF0..=0xF7 => 3,
        0xF8..=0xFB => 4,
        _ => 5,
    }
}

/// ConvertUTF.c's `offsetsFromUTF8`.
const OFFSETS_FROM_UTF8: [u32; 6] = [
    0x00000000, 0x00003080, 0x000E2080, 0x03C82080, 0xFA082080, 0x82082080,
];

/// texmfmp.c's `topenin` and XeTeX_ext.c's `makeutf16name` decode UTF-8 so:
/// no check of the continuation bytes (a missing one is a 0).
fn decode_utf8_lenient(s: &[u8]) -> Vec<u32> {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let mut rval = s[i] as u32;
        i += 1;
        let extra = bytes_from_utf8(rval);
        for _ in 0..extra {
            rval <<= 6;
            if i < s.len() {
                rval = rval.wrapping_add(s[i] as u32);
                i += 1;
            }
        }
        out.push(rval.wrapping_sub(OFFSETS_FROM_UTF8[extra as usize]));
    }
    out
}

/// xetex.ch [29.519]'s `append_to_name` for one UTF-16 code unit (`k`, the
/// position, is that of the last byte written), used where a string becomes a
/// C string outside the generated code (`runsystem`'s command).
fn utf16_to_name(units: &[i32]) -> Vec<u8> {
    let mut n: Vec<u8> = vec![];
    for &c in units {
        let c = c as i64;
        if c < 0x80 {
            n.push(c as u8);
        } else if c < 0x800 {
            n.push((0xC0 + c / 0x40) as u8);
            n.push((0x80 + c % 0x40) as u8);
        } else if c < 0xD800 {
            n.push((0xE0 + c / 0x1000) as u8);
            n.push((0x80 + (c % 0x1000) / 0x40) as u8);
            n.push((0x80 + c % 0x40) as u8);
        } else if c < 0xDC00 {
            n.push((0xF0 + (c - 0xD7C0) / 0x1000) as u8);
            n.push((0x80 + ((c - 0xD7C0) % 0x1000) / 0x4) as u8);
            n.push((0x80 + (c - 0xD7C0) % 0x4 * 0x10) as u8);
            n.push(0x80);
        } else if c < 0xE000 && n.len() >= 4 {
            let k = n.len();
            n[k - 2] = n[k - 2].wrapping_add(((c - 0xDC00) / 0x40) as u8);
            n[k - 1] = n[k - 1].wrapping_add(((c - 0xDC00) % 0x40) as u8);
        } else if c < 0x10000 {
            n.push((0xE0 + c / 0x1000) as u8);
            n.push((0x80 + (c % 0x1000) / 0x40) as u8);
            n.push((0x80 + c % 0x40) as u8);
        } else {
            n.extend_from_slice(&[0xEF, 0xBF, 0xBD]);
        }
    }
    n
}

/// The run's file lookup: `kpse_find_file(name, format, must_exist)` the way
/// web2c's `open_input` asks it, through the pdfTeX engine's resolver.
///
/// A font metric file that must exist is asked for with `must_exist`, as
/// `open_input` asks: kpathsea then runs `mktextfm` for a name it does not
/// find (an EC or Sauter font at a size without a TFM file is made on the
/// spot), and writes `mktextfm NAME` to `missfont.log` when that fails.
/// A format file keeps the plain lookup: for a missing one kpathsea would
/// run `mktexfmt`, which is not taken up here.
fn lookup(name: &str, format: Format, must_exist: bool) -> Option<String> {
    if format == Format::Tex && must_exist {
        flashtex_engine::system::find_input(name)
    } else if format == Format::Tfm && must_exist {
        flashtex_engine::system::find_file_must_exist(name, format)
    } else {
        flashtex_engine::system::find_file(name, format)
    }
}

impl Globals {
    /// `name_of_file[1..name_length]`, the UTF-8 bytes of a file name.
    fn raw_name_bytes(&self) -> Vec<u8> {
        let n = (self.name_length.max(0) as usize).min(self.name_of_file.len());
        self.name_of_file[..n].to_vec()
    }

    /// The same as a `String` (a name that is not UTF-8 is read lossily),
    /// as web2c's C side sees it (`nameoffile + 1`, a C string): it ends at
    /// a NUL (`^^@`) in the name, so `\input b^^@zz` reads `b.tex` and
    /// `\openout1=w^^@x.tex` writes `w`, as XeTeX does. `make_utf16_name`
    /// and the strings TeX keeps use the whole name (`raw_name_bytes`).
    pub(crate) fn raw_file_name(&self) -> String {
        let bytes = self.raw_name_bytes();
        let c = bytes.split(|&b| b == 0).next().unwrap_or_default();
        String::from_utf8_lossy(c).into_owned()
    }

    /// Replace `name_of_file` by `name` (UTF-8), as web2c does after opening
    /// a file, with a 0 after it (xetex.ch's C string).
    fn set_name_of_file(&mut self, name: &[u8]) {
        let n = name.len();
        if n <= self.name_of_file.len() {
            self.name_of_file.fill(b' ');
            self.name_of_file[..n].copy_from_slice(name);
            if n < self.name_of_file.len() {
                self.name_of_file[n] = 0;
            }
            self.name_length = n as i32;
        }
    }

    /// Where to open an input file (lib/openclose.c's `open_input`): a
    /// relative name in `-output-directory` first, else looked up by the
    /// resolver. The path found is written back into `name_of_file` without
    /// the `./` kpathsea puts in front of a file in the current directory
    /// (unless the name asked for had it), as openclose.c does;
    /// `fullnameoffile` keeps it.
    fn input_path(&mut self, format: Format, must_exist: bool) -> Option<String> {
        self.host.full_name_of_file = None;
        let s = self.raw_file_name();
        if format == Format::Tfm {
            // kpathsea's own reads at the first TFM lookup (`-recorder`)
            flashtex_engine::system::recorder_fontmaps();
        }
        let mut found = None;
        // The output-directory shortcut is confined as the pdfTeX engine's
        // `find_input` confines it (FLASHTEX_CONFINE_READS: the name's rule,
        // and what was found, followed through links, inside an allowed
        // root); the resolver's lookups below confine themselves.
        if let Some(dir) = run().output_directory {
            if !s.starts_with('/') && flashtex_engine::system::input_name_confined_ok(&s) {
                let p = format!("{dir}/{s}");
                if Path::new(&p).is_file()
                    && flashtex_engine::system::confined_found_ok(&s, &p, format, false)
                {
                    // the read journal's entry, as the pdfTeX engine's
                    // `find_input` notes its shortcut (a lookup notes
                    // what it finds)
                    flashtex_engine::system::note_file(&p);
                    found = Some(p);
                }
            }
        }
        let (found, searched) = match found {
            Some(p) => (p, false),
            // a resident engine's format directory, as a child's
            // `TEXFORMATS=DIR:` searches it: that directory, then the
            // default path
            None => match self.resident_format(format, &s) {
                Some(p) => (p, true),
                None => (lookup(&s, format, must_exist)?, true),
            },
        };
        self.host.full_name_of_file = Some(found.clone());
        let shown = match found.strip_prefix("./") {
            Some(rest) if searched && !rest.is_empty() && !s.starts_with("./") => rest,
            _ => found.as_str(),
        };
        // (openclose.c: `recorder_record_input (nameoffile + 1)`)
        flashtex_engine::system::recorder_record_input(shown);
        let shown = shown.as_bytes().to_vec();
        self.set_name_of_file(&shown);
        Some(found)
    }

    /// lib/openclose.c's `open_output`: a relative name goes into
    /// `-output-directory`; if it cannot be created there, into texmf.cnf's
    /// `TEXMFOUTPUT`. The name opened is written back into `name_of_file`.
    fn open_output_file(&mut self) -> Option<File> {
        self.open_output_file_noted(true)
    }

    /// `open_output_file`; `record` false for the PDF-mode output, which
    /// TeX Live's XeTeX never opens itself (XeTeX_ext.c's `open_dvi_output`
    /// pipes to xdvipdfmx and calls `open_output`, the recorder's
    /// `OUTPUT` line, only with `-no-pdf`).
    fn open_output_file_noted(&mut self, record: bool) -> Option<File> {
        let name = self.raw_file_name();
        let absolute = name.starts_with('/');
        let mut fname = name.clone();
        let out_dir = run().output_directory;
        if let Some(dir) = &out_dir {
            if !absolute {
                fname = format!("{dir}/{name}");
            }
        }
        // (a resident run keeps what the file held: a cancelled run puts
        // it back, `crate::resident`)
        if let Some(r) = self.host.resident.as_mut() {
            r.guard_out(&fname);
            flashtex_engine::system::output_opening(&fname);
        }
        let mut f = File::create(&fname).ok();
        if f.is_none() && !absolute {
            // (the host's runs: `chapters/one.aux` under the output
            // directory, `flashtex_engine::system::make_output_subdir`)
            if let Some(dir) = &out_dir {
                if flashtex_engine::system::make_output_subdir(dir, &name) {
                    f = File::create(&fname).ok();
                }
            }
        }
        if f.is_none() && !absolute {
            if let Some(out) = texmf_var("TEXMFOUTPUT").filter(|v| !v.is_empty()) {
                fname = format!("{out}/{name}");
                if let Some(r) = self.host.resident.as_mut() {
                    r.guard_out(&fname);
                    flashtex_engine::system::output_opening(&fname);
                }
                f = File::create(&fname).ok();
            }
        }
        if f.is_some() {
            flashtex_engine::system::note_output(&fname);
            // (openclose.c: `recorder_record_output (fname)`)
            if record {
                flashtex_engine::system::recorder_record_output(&fname);
            }
            // a resident run's output opens, in order (`crate::ckpt`: a
            // file opened again after a checkpoint cannot be cut back to it)
            if let Some(r) = self.host.resident.as_mut() {
                r.opens.push(fname.clone());
                flashtex_engine::system::output_opened(&fname);
            }
        }
        if f.is_some() && fname != name {
            let b = fname.as_bytes().to_vec();
            self.set_name_of_file(&b);
        }
        f
    }

    // ---- the overrides of tools/web2rust (tex.web §§27-28, 31, 37) -------

    pub fn a_open_in(&mut self, f: &mut AlphaFile) -> bool {
        self.u_open_in(f, crate::generated::consts::kpse_tex_format, RAW, 0)
    }

    pub fn a_open_out(&mut self, f: &mut AlphaFile) -> bool {
        *f = AlphaFile::default();
        f.err = 1;
        match self.open_output_file() {
            Some(h) => {
                f.output = Some(BufWriter::new(Box::new(h)));
                f.path = Some(self.raw_file_name());
                f.err = 0;
                true
            }
            None => false,
        }
    }

    pub fn b_open_in(&mut self, f: &mut ByteFile) -> bool {
        *f = ByteFile::default();
        f.err = 1;
        let Some(name) = self.input_path(Format::Tfm, true) else {
            return false;
        };
        match File::open(&name) {
            Ok(h) => {
                f.input = Some(BufReader::new(h));
                f.path = Some(name);
                f.err = 0;
                // Pascal's `reset` leaves `f^` holding the first component.
                get_byte(f);
                true
            }
            Err(_) => false,
        }
    }

    pub fn b_open_out(&mut self, f: &mut ByteFile) -> bool {
        *f = ByteFile::default();
        match self.open_output_file() {
            Some(h) => {
                f.output = Some(BufWriter::new(h));
                f.path = Some(self.raw_file_name());
                f.err = 0;
                true
            }
            None => {
                f.err = 1;
                false
            }
        }
    }

    pub fn w_open_in(&mut self, f: &mut WordFile) -> bool {
        *f = WordFile::default();
        f.err = 1;
        let Some(name) = self.input_path(Format::Fmt, true) else {
            return false;
        };
        match std::fs::read(&name) {
            Ok(data) => {
                f.input = Some(WordIn { data, pos: 0 });
                f.path = Some(name);
                f.err = 0;
                get_word(f);
                true
            }
            Err(_) => false,
        }
    }

    pub fn w_open_out(&mut self, f: &mut WordFile) -> bool {
        *f = WordFile::default();
        match self.open_output_file() {
            Some(h) => {
                f.output = Some(BufWriter::new(h));
                f.path = Some(self.raw_file_name());
                f.err = 0;
                true
            }
            None => {
                f.err = 1;
                false
            }
        }
    }

    pub fn a_close(&mut self, f: &mut AlphaFile) {
        f.close();
    }
    pub fn b_close(&mut self, f: &mut ByteFile) {
        f.close();
    }
    pub fn w_close(&mut self, f: &mut WordFile) {
        if f.input.is_some() {
            if let Some(p) = std::env::var_os("FLASHTEX_LOADED_STATE").filter(|p| !p.is_empty()) {
                self.write_loaded_state(Path::new(&p));
            }
        }
        f.close();
    }

    /// `FLASHTEX_LOADED_STATE=PATH` (verification only): the state when the
    /// format file is closed, after `load_fmt_file`, written to PATH as one
    /// line per 64 KiB block of the word space (the scalars spilled into
    /// it): the block's array, its offset and an FNV-1a hash of its bytes;
    /// and first one line per scalar global (`scalar N`, the Nth in
    /// `visit_scalars`' order) with its hash.
    /// Two runs whose files are equal are in the same state there, so
    /// everything after it is the same (changes/virtex.ch's
    /// `initex_tables`, tools/unicode-m3/identical.py `--loaded-state`).
    fn write_loaded_state(&mut self, path: &Path) {
        /// Each scalar global's hash, in `visit_scalars`' order.
        struct Each(Vec<u64>);
        impl flashtex_engine::arena::Visit for Each {
            fn pod<T: Copy>(&mut self, x: &mut T) {
                let n = std::mem::size_of::<T>();
                // SAFETY: as `arena::Spill`: the engine's scalars are plain
                // data without padding.
                let b = unsafe { std::slice::from_raw_parts(x as *const T as *const u8, n) };
                let mut h: u64 = 0xcbf2_9ce4_8422_2325;
                for &c in b {
                    h = (h ^ u64::from(c)).wrapping_mul(0x0000_0100_0000_01b3);
                }
                self.0.push(h);
            }
        }
        let mut each = Each(Vec::new());
        self.visit_scalars(&mut each);
        self.spill_scalars();
        let bytes = self.arena.bytes();
        let mut out = String::new();
        // `scalar N`: the Nth `v.pod`/`v.arr_len` of `visit_scalars`
        for (i, h) in each.0.iter().enumerate() {
            out.push_str(&format!("scalar {i}\t-\t{h:016x}\n"));
        }
        for (i, block) in bytes.chunks(1 << 16).enumerate() {
            let off = i << 16;
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            for &b in block {
                h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
            }
            let (r, _) = self.arena.region_at(off);
            out.push_str(&format!("{}\t{off}\t{h:016x}\n", r.name));
        }
        let _ = std::fs::write(path, out);
    }

    pub fn a_make_name_string(&mut self, _f: &mut AlphaFile) -> i32 {
        self.make_name_string()
    }
    pub fn b_make_name_string(&mut self, _f: &mut ByteFile) -> i32 {
        self.make_name_string()
    }
    pub fn w_make_name_string(&mut self, _f: &mut WordFile) -> i32 {
        self.make_name_string()
    }

    /// XeTeX_ext.c's `get_uni_c`: the next character of a Unicode file in
    /// its encoding, or -1 at the end of the file. A bad UTF-8 sequence is
    /// reported (`bad_utf8_warning`) and read as U+FFFD.
    fn get_uni_c(&mut self, f: &mut AlphaFile) -> i32 {
        if f.saved_char != -1 {
            let r = f.saved_char;
            f.saved_char = -1;
            return r;
        }
        match f.encoding_mode {
            UTF8 => {
                let first = f.getc();
                if first == -1 {
                    return -1;
                }
                let mut rval = first as u32;
                let extra = bytes_from_utf8(rval);
                if extra >= 4 {
                    self.bad_utf8_warning();
                    return 0xFFFD;
                }
                for _ in 0..extra {
                    let c = f.getc();
                    if !(0x80..0xC0).contains(&c) {
                        if c != -1 {
                            f.ungetc(c);
                        }
                        self.bad_utf8_warning();
                        return 0xFFFD;
                    }
                    rval = (rval << 6).wrapping_add(c as u32);
                }
                let r = rval.wrapping_sub(OFFSETS_FROM_UTF8[extra as usize]) as i32;
                if !(0..=0x10FFFF).contains(&r) {
                    self.bad_utf8_warning();
                    return 0xFFFD;
                }
                r
            }
            UTF16BE | UTF16LE => {
                let be = f.encoding_mode == UTF16BE;
                let unit = |f: &mut AlphaFile| -> i32 {
                    let a = f.getc();
                    if a == -1 {
                        return -1;
                    }
                    let b = f.getc();
                    // C adds getc's -1 at the end of the file, as here.
                    if be {
                        (a << 8) + b
                    } else {
                        a + (b << 8)
                    }
                };
                let mut rval = unit(f);
                if rval == -1 {
                    return -1;
                }
                if (0xD800..=0xDBFF).contains(&rval) {
                    let lo = unit(f);
                    if (0xDC00..=0xDFFF).contains(&lo) {
                        rval = 0x10000 + (rval - 0xD800) * 0x400 + (lo - 0xDC00);
                    } else {
                        rval = 0xFFFD;
                        f.saved_char = lo;
                    }
                } else if (0xDC00..=0xDFFF).contains(&rval) {
                    rval = 0xFFFD;
                }
                rval
            }
            // XeTeX_ext.c's `input_line` reads a line's bytes and converts
            // them with `ucnv_toAlgorithmic` (`input_ln_icu` does so for
            // `crate::ucnv`'s converters); the multi-byte converters are
            // stateless and no sequence holds a LF or CR, so a character at
            // a time (a sequence cut by the line's end replaced) is the same
            ICUMAPPING => match f.cnv {
                Some(InputCnv::Cnv(crate::icu_cnv::Cnv::Mbcs(m))) => {
                    let mut back = Vec::new();
                    let c = m.read(&mut || f.getc(), &mut back);
                    for &b in back.iter().rev() {
                        f.ahead.push_front(b);
                    }
                    c
                }
                Some(InputCnv::Cnv(crate::icu_cnv::Cnv::Iso2022(m))) => {
                    if f.decoded.is_empty() {
                        // the line, converted from the initial state, then
                        // its LF or CR (a LF for a last line without one:
                        // input_ln ends the line the same way)
                        let mut line = Vec::new();
                        let end = loop {
                            match f.getc() {
                                c if c < 0 || c == b'\n' as i32 || c == b'\r' as i32 => break c,
                                c => line.push(c as u8),
                            }
                        };
                        if end < 0 && line.is_empty() {
                            return -1;
                        }
                        // input_line tests skipNextLF against the raw
                        // line's first byte: a line that converts to
                        // nothing (an escape sequence alone) after a CR is
                        // a line, not the LF of a CRLF
                        if f.skip_next_lf && !(line.is_empty() && end == b'\n' as i32) {
                            f.skip_next_lf = false;
                        }
                        f.decoded
                            .extend(m.decode(&line).into_iter().map(|c| c as i32));
                        f.decoded
                            .push_back(if end < 0 { b'\n' as i32 } else { end });
                    }
                    f.decoded.pop_front().unwrap_or(-1)
                }
                // `input_ln_icu` reads these; `icu_cnv` gives only the two above
                _ => f.getc(),
            },
            // RAW
            _ => f.getc(),
        }
    }

    /// `tex.web` §31's `input_ln` as XeTeX_ext.c's `input_line` does it: a
    /// line of the file, up to a LF or a CR (a LF right after a CR belongs
    /// to the line before), into `buffer[first..last-1]` as Unicode scalars,
    /// with trailing spaces (and CRs and LFs) removed; false at the end of
    /// the file. `bypass_eoln` is not needed: lines are read whole.
    pub fn input_ln(&mut self, f: &mut AlphaFile, _bypass_eoln: bool) -> bool {
        self.resident_poll();
        let buf_size = crate::generated::consts::buf_size;
        self.last = self.first;
        if f.encoding_mode == ICUMAPPING {
            if let Some(InputCnv::Ucnv(cnv)) = f.cnv {
                return self.input_ln_icu(f, cnv);
            }
        }
        let mut i = self.get_uni_c(f);
        if f.skip_next_lf {
            f.skip_next_lf = false;
            if i == b'\n' as i32 {
                i = self.get_uni_c(f);
            }
        }
        if self.last < buf_size && i != -1 && i != b'\n' as i32 && i != b'\r' as i32 {
            self.buffer[self.last as usize] = i;
            self.last += 1;
        }
        if i != -1 && i != b'\n' as i32 && i != b'\r' as i32 {
            while self.last < buf_size {
                i = self.get_uni_c(f);
                if i == -1 || i == b'\n' as i32 || i == b'\r' as i32 {
                    break;
                }
                self.buffer[self.last as usize] = i;
                self.last += 1;
            }
        }
        if i == -1 && self.last == self.first {
            return false;
        }
        if i != -1 && i != b'\n' as i32 && i != b'\r' as i32 {
            // XeTeX_ext.c's `buffer_overflow`.
            eprintln!("! Unable to read an entire line---bufsize={buf_size}.");
            eprintln!("Please increase buf_size in texmf.cnf.");
            exit_process(self, 1);
        }
        // `\XeTeXinputnormalization` 1 (NFC) or 2 (NFD): C reads the line
        // into `utf32Buf` and `apply_normalization` writes the normalized
        // characters at `first` and sets `last`; any other value reads the
        // line as it is (TeX Live 2026's xetex leaves the line alone for 3
        // and -1). TECkit failing, a result longer than the room left in
        // `buffer` included, is C's `buffer_overflow`.
        let norm = self.get_input_normalization_state();
        if norm == 1 || norm == 2 {
            let text: Vec<u32> = self.buffer[self.first as usize..self.last as usize]
                .iter()
                .map(|&c| c as u32)
                .collect();
            let room = (buf_size - self.first).max(0) as usize;
            match self.normalize_utf32(&text, norm == 2, room) {
                Some(out) => {
                    for (k, c) in out.iter().enumerate() {
                        self.buffer[self.first as usize + k] = *c as i32;
                    }
                    self.last = self.first + out.len() as i32;
                }
                None => {
                    eprintln!("! Unable to read an entire line---bufsize={buf_size}.");
                    eprintln!("Please increase buf_size in texmf.cnf.");
                    exit_process(self, 1);
                }
            }
        }
        if i == b'\r' as i32 {
            f.skip_next_lf = true;
        }
        self.buffer[self.last as usize] = b' ' as i32;
        if self.last >= self.max_buf_stack {
            self.max_buf_stack = self.last;
        }
        while self.last > self.first {
            let c = self.buffer[(self.last - 1) as usize];
            if c == b' ' as i32 || c == b'\r' as i32 || c == b'\n' as i32 {
                self.last -= 1;
            } else {
                break;
            }
        }
        true
    }

    /// `input_line`'s `ICUMAPPING` branch: the line's bytes, up to a LF or
    /// a CR (a LF right after a CR belongs to the line before), converted
    /// by the file's ICU converter (`ucnv_toAlgorithmic` into UTF-32,
    /// `crate::ucnv::to_unicode`). ICU reports a result that fills its room
    /// exactly, or overflows it, as an error: `conversion_error` reports it
    /// and the line is the end of the file.
    fn input_ln_icu(&mut self, f: &mut AlphaFile, cnv: crate::ucnv::Converter) -> bool {
        let buf_size = crate::generated::consts::buf_size;
        let (lf, cr) = (b'\n' as i32, b'\r' as i32);
        let mut bytes: Vec<u8> = Vec::new();
        let mut i = f.getc();
        if f.skip_next_lf {
            f.skip_next_lf = false;
            if i == lf {
                i = f.getc();
            }
        }
        if i != -1 && i != lf && i != cr {
            bytes.push(i as u8);
            while (bytes.len() as i64) < buf_size as i64 {
                i = f.getc();
                if i == -1 || i == lf || i == cr {
                    break;
                }
                bytes.push(i as u8);
            }
        }
        if i == -1 && bytes.is_empty() {
            return false;
        }
        if i != -1 && i != lf && i != cr {
            eprintln!("! Unable to read an entire line---bufsize={buf_size}.");
            eprintln!("Please increase buf_size in texmf.cnf.");
            exit_process(self, 1);
        }
        let mut chars = Vec::with_capacity(bytes.len());
        // (no input: `ucnv_convertAlgorithmic` does not call the converter)
        if !bytes.is_empty() {
            let mut cnv = cnv;
            crate::ucnv::to_unicode_mut(&mut cnv, &bytes, &mut chars);
            // the state x11-compound-text carries to the next line
            f.cnv = Some(InputCnv::Ucnv(cnv));
        }
        let norm = self.get_input_normalization_state();
        // the room `ucnv_toAlgorithmic` is given, in characters: `utf32Buf`
        // (`bufsize`) to normalize, else `buffer[first..bufsize-1]`
        let room = if norm == 1 || norm == 2 {
            buf_size.max(0) as usize
        } else {
            (buf_size - self.first).max(0) as usize
        };
        // (no input: `ucnv_convertAlgorithmic` returns at once)
        if !bytes.is_empty() && chars.len() >= room {
            let err = if chars.len() > room {
                crate::ucnv::U_BUFFER_OVERFLOW_ERROR
            } else {
                crate::ucnv::U_STRING_NOT_TERMINATED_WARNING
            };
            // XeTeX_ext.c's `conversion_error`
            self.begin_diagnostic();
            self.print_nl(b'U' as i32);
            self.print_c_bytes(b"nicode conversion failed (ICU error code = ");
            self.print_int(err);
            self.print_c_bytes(b") discarding any remaining text");
            self.end_diagnostic(true);
            return false;
        }
        if norm == 1 || norm == 2 {
            let room = (buf_size - self.first).max(0) as usize;
            match self.normalize_utf32(&chars, norm == 2, room) {
                Some(out) => {
                    for (k, c) in out.iter().enumerate() {
                        self.buffer[self.first as usize + k] = *c as i32;
                    }
                    self.last = self.first + out.len() as i32;
                }
                None => {
                    eprintln!("! Unable to read an entire line---bufsize={buf_size}.");
                    eprintln!("Please increase buf_size in texmf.cnf.");
                    exit_process(self, 1);
                }
            }
        } else {
            for (k, c) in chars.iter().enumerate() {
                self.buffer[self.first as usize + k] = *c as i32;
            }
            self.last = self.first + chars.len() as i32;
        }
        if i == cr {
            f.skip_next_lf = true;
        }
        self.buffer[self.last as usize] = b' ' as i32;
        if self.last >= self.max_buf_stack {
            self.max_buf_stack = self.last;
        }
        while self.last > self.first {
            let c = self.buffer[(self.last - 1) as usize];
            if c == b' ' as i32 || c == cr || c == lf {
                self.last -= 1;
            } else {
                break;
            }
        }
        true
    }

    /// `tex.web` §37 with texmfmp.c's `topenin`: the command line, decoded
    /// from UTF-8, is the first line; else the terminal is asked.
    pub fn init_terminal(&mut self) -> bool {
        // a resident engine's terminal has nothing to read (its runs are
        // `-interaction=nonstopmode`; one that asks gets the end of the
        // file, as a run whose standard input is /dev/null)
        let mut term = if self.host.resident.is_some() {
            AlphaFile::empty_input()
        } else {
            AlphaFile {
                input: Some(TextIn::Stdin),
                at_eof: false,
                encoding_mode: UTF8,
                ..Default::default()
            }
        };
        self.buffer[self.first as usize] = 0;
        if let Some(line) = self.host.first_line.take() {
            let mut k = self.first;
            for c in decode_utf8_lenient(&line) {
                self.buffer[k as usize] = c as i32;
                k += 1;
            }
            self.buffer[k as usize] = 0;
        }
        self.last = self.first;
        while self.buffer[self.last as usize] != 0 {
            self.last += 1;
        }
        // One past the last non-space character, ignoring line terminators.
        while self.last > self.first {
            let c = self.buffer[(self.last - 1) as usize];
            if c == b' ' as i32 || c == b'\r' as i32 || c == b'\n' as i32 {
                self.last -= 1;
            } else {
                break;
            }
        }
        let r = loop {
            if self.last > self.first {
                self.cur_input.loc_field = self.first;
                while self.cur_input.loc_field < self.last
                    && self.buffer[self.cur_input.loc_field as usize] == b' ' as i32
                {
                    self.cur_input.loc_field += 1;
                }
                if self.cur_input.loc_field < self.last {
                    break true;
                }
            }
            print!("**");
            let _ = std::io::stdout().flush();
            if !self.input_ln(&mut term, true) {
                println!();
                println!("! End of file on the terminal... why?");
                break false;
            }
            self.cur_input.loc_field = self.first;
            while self.cur_input.loc_field < self.last
                && self.buffer[self.cur_input.loc_field as usize] == b' ' as i32
            {
                self.cur_input.loc_field += 1;
            }
            if self.cur_input.loc_field < self.last {
                break true;
            }
            println!("Please type the name of your input file.");
            self.last = self.first;
        };
        self.term_in = term;
        r
    }

    // ---- XeTeX_ext.c's Unicode files (changes/ext.ch) ---------------------

    /// `u_open_in`: open the file named in `name_of_file` as a TeX input
    /// and settle its encoding: `mode` (`AUTO` sniffs a byte order mark or
    /// a zero byte, else UTF-8).
    pub fn u_open_in(
        &mut self,
        f: &mut AlphaFile,
        _filefmt: i32,
        in_mode: i32,
        encoding_data: i32,
    ) -> bool {
        *f = AlphaFile::default();
        f.err = 1;
        let s = self.raw_file_name();
        if let Some(cmd) = s.strip_prefix('|') {
            if !run().shell_enabled {
                return false;
            }
            self.host.full_name_of_file = Some(s.clone());
            // (texmfmp.c: `recorder_record_input (fname + 1)`)
            flashtex_engine::system::recorder_record_input(cmd);
            // texmfmp.c's `runpopen`, as the pdfTeX engine runs it: in
            // restricted mode (`-shell-restricted`, or texmf.cnf's
            // `shell_escape = p`) only a command in `shell_escape_commands`
            // runs; any other is refused, as `\write18` refuses it.
            let Some(mut child) = flashtex_engine::system::run_popen_in(cmd) else {
                return false;
            };
            let Some(out) = child.stdout.take() else {
                return false;
            };
            f.input = Some(TextIn::Pipe(BufReader::new(out)));
            f.child = Some(child);
            // texmfmp.c's `u_open_in_or_pipe` sniffs no byte order mark
            // on a pipe (it cannot rewind one): `AUTO` is UTF-8 there, and
            // the command's first bytes are the first line's.
            f.err = 0;
            f.at_eof = false;
            let mode = if in_mode == AUTO { UTF8 } else { in_mode };
            self.set_input_file_encoding(f, mode, encoding_data);
            return true;
        } else {
            let must_exist = self.host.tex_input_type;
            let Some(name) = self.input_path(Format::Tex, must_exist) else {
                return false;
            };
            // (opened all the same: an unreadable file is none)
            let noted = flashtex_engine::system::noted_text(&name);
            let Ok(h) = File::open(&name) else {
                return false;
            };
            let src = noted.map_or(TextSrc::Disk(h), TextSrc::kept);
            f.input = Some(TextIn::File(BufReader::new(src)));
            f.path = Some(name);
        }
        f.err = 0;
        f.at_eof = false;
        let mut mode = in_mode;
        if mode == AUTO {
            let b1 = f.getc();
            let b2 = f.getc();
            if b1 == 0xfe && b2 == 0xff {
                mode = UTF16BE;
            } else if b2 == 0xfe && b1 == 0xff {
                mode = UTF16LE;
            } else if b1 == 0 && b2 != 0 {
                mode = UTF16BE;
                f.rewind();
            } else if b2 == 0 && b1 != 0 {
                mode = UTF16LE;
                f.rewind();
            } else if b1 == 0xef && b2 == 0xbb {
                let b3 = f.getc();
                if b3 == 0xbf {
                    mode = UTF8;
                }
            }
            if mode == AUTO {
                f.rewind();
                mode = UTF8;
            }
        }
        self.set_input_file_encoding(f, mode, encoding_data);
        true
    }

    /// `u_close_inout`.
    pub fn u_close(&mut self, f: &mut AlphaFile) {
        f.close();
    }

    /// `setinputfileencoding`: for `ICUMAPPING`, the ICU converter named by
    /// string `data` ([`InputCnv::open`]); one that does not open is
    /// reported and the file read as bytes.
    pub fn set_input_file_encoding(&mut self, f: &mut AlphaFile, in_mode: i32, data: i32) {
        f.cnv = None;
        match in_mode {
            UTF8 | UTF16BE | UTF16LE | RAW => f.encoding_mode = in_mode,
            ICUMAPPING => {
                let name = tex_string_utf8(self, data);
                let err = match InputCnv::open(&name) {
                    Ok(c) => {
                        f.encoding_mode = ICUMAPPING;
                        f.cnv = Some(c);
                        return;
                    }
                    Err(e) => e,
                };
                self.begin_diagnostic();
                self.print_nl(b'E' as i32);
                self.print_c_bytes(b"rror ");
                self.print_int(err);
                self.print_c_bytes(b" creating Unicode converter for `");
                self.print_c_bytes(&name);
                self.print_c_bytes(b"'; reading as raw bytes");
                self.end_diagnostic(true);
                f.encoding_mode = RAW;
            }
            // C leaves the mode alone (AUTO is resolved before)
            _ => {}
        }
    }

    /// XeTeX_ext.c's `printcstring`: each byte by `print_char`.
    fn print_c_bytes(&mut self, s: &[u8]) {
        for &b in s {
            self.print_char(b as i32);
        }
    }

    /// `getencodingmodeandinfo`: the encoding named in `name_of_file`
    /// (`\XeTeXinputencoding`, `\XeTeXdefaultencoding`). A name other than
    /// XeTeX's built-in ones is an ICU converter ([`InputCnv::open`]),
    /// whose name becomes a new string (`enc_info`); a name ICU does not
    /// know is reported and read as bytes. A converter ICU has and this
    /// port does not is reported as unknown too (S1).
    pub fn get_encoding_mode_and_info(&mut self, enc_info: &mut i32) -> i32 {
        *enc_info = 0;
        let raw = self.raw_name_bytes();
        let raw = &raw[..raw.iter().position(|&b| b == 0).unwrap_or(raw.len())];
        let n = raw.to_ascii_lowercase();
        match &n[..] {
            b"auto" => return AUTO,
            b"utf8" => return UTF8,
            b"utf16" => {
                return if cfg!(target_endian = "big") {
                    UTF16BE
                } else {
                    UTF16LE
                }
            }
            b"utf16be" => return UTF16BE,
            b"utf16le" => return UTF16LE,
            b"bytes" => return RAW,
            _ => {}
        }
        if InputCnv::open(raw).is_ok() {
            *enc_info = self.make_string_utf8(raw);
            return ICUMAPPING;
        }
        self.begin_diagnostic();
        self.print_nl(b'U' as i32);
        self.print_c_bytes(b"nknown encoding `");
        self.print_c_bytes(raw);
        self.print_c_bytes(b"'; reading as raw bytes");
        self.end_diagnostic(true);
        RAW
    }

    /// `makeutf16name`: `name_of_file16[0..name_length16-1]` from
    /// `name_of_file`.
    pub fn make_utf16_name(&mut self) {
        let bytes = self.raw_name_bytes();
        let mut t = 0usize;
        for c in decode_utf8_lenient(&bytes) {
            if c > 0xffff {
                let r = c - 0x10000;
                self.name_of_file16[t] = (0xd800 + r / 0x400) as i32;
                t += 1;
                self.name_of_file16[t] = (0xdc00 + r % 0x400) as i32;
                t += 1;
            } else {
                self.name_of_file16[t] = c as i32;
                t += 1;
            }
        }
        self.name_length16 = t as i32;
    }

    /// `printcstring(nameoffile+1)`: the bytes of `name_of_file`, each
    /// printed as a character.
    pub fn print_name_of_file_c(&mut self) {
        for b in self.raw_name_bytes() {
            if b == 0 {
                break;
            }
            self.print_c_char(b);
        }
    }

    /// `printchar` of a C string's `char`, which is signed: a byte above
    /// 127 is a negative number, below " ", so it prints as `^^` and the
    /// byte 64 above it.
    pub(crate) fn print_c_char(&mut self, b: u8) {
        let to_string = self.selector > crate::generated::consts::pseudo;
        if b < 128 || to_string || self.doing_special {
            return self.print_char(b as i32);
        }
        if (self.eight_bit_p as i32) == 0 {
            self.print_raw_char(b'^' as i32, true);
            self.print_raw_char(b'^' as i32, true);
            return self.print_raw_char(b.wrapping_add(64) as i32, true);
        }
        self.print_raw_char(b as i32, true);
    }

    /// texmfmp.c's `loadpoolstrings` (tex-binpool.ch): the pool's strings,
    /// byte by byte, after the 65536 single-character strings; the last
    /// string made, or 0 if they would take more than `spare_size`.
    pub fn load_pool_strings(&mut self, spare_size: i32) -> i32 {
        let mut g = 0;
        let mut total: i64 = 0;
        for line in POOL.lines() {
            let b = line.as_bytes();
            if b.first() == Some(&b'*') {
                break;
            }
            if b.len() < 2 {
                continue;
            }
            let s = &b[2..];
            total += s.len() as i64;
            if total >= spare_size as i64 {
                return 0;
            }
            for &c in s {
                self.str_pool[self.pool_ptr as usize] = c as i32;
                self.pool_ptr += 1;
            }
            g = self.make_string();
        }
        g
    }

    // ---- the XDV file -----------------------------------------------------

    /// XeTeX_ext.c's `open_dvi_output`: with `-no-pdf`, `open_output`;
    /// otherwise the PDF file is opened for FlashTeX's output (where xetex
    /// opens its pipe to xdvipdfmx) and the XDV stream goes to memory, to be
    /// read page by page (`crate::out`).
    pub fn dvi_open_out(&mut self, f: &mut ByteFile) -> bool {
        if self.host.no_pdf.0 || self.host.out.is_none() {
            return self.b_open_out(f);
        }
        *f = ByteFile::default();
        match self.open_output_file_noted(false) {
            Some(h) => {
                let name = self.raw_file_name();
                if let Some(out) = self.host.out.as_mut() {
                    out.pdf = Some(h);
                    out.pdf_name = name.clone();
                }
                f.mem = Some(MemSink::default());
                f.path = Some(name);
                f.err = 0;
                true
            }
            None => {
                f.err = 1;
                false
            }
        }
    }

    /// `dviclose`: 0, or the error the close reported (errno); in PDF mode
    /// the output's return code.
    pub fn dvi_close(&mut self, f: &mut ByteFile) -> i32 {
        if f.mem.is_some() {
            let rc = crate::out::finish(self);
            f.close();
            f.mem = None;
            return rc;
        }
        let r = match f.output.as_mut() {
            Some(w) => match w.flush() {
                Ok(()) => 0,
                Err(e) => e.raw_os_error().unwrap_or(5),
            },
            None => 0,
        };
        f.close();
        r
    }

    /// C's `fflush` on the output file (the driver's pipe, phase 3).
    pub fn fflush(&mut self, f: &mut ByteFile) {
        if f.mem.is_some() {
            // `ship_out` has written a page (PDF mode).
            crate::out::page_done(self, f);
            return;
        }
        f.flush();
    }

    /// `print_c_string(strerror(k))`.
    pub fn print_strerror(&mut self, k: i32) {
        let msg = std::io::Error::from_raw_os_error(k).to_string();
        // Rust appends " (os error N)" to the C message.
        let msg = msg.split(" (os error").next().unwrap_or("").to_string();
        for b in msg.bytes() {
            self.print_char(b as i32);
        }
    }

    // ---- changes/virtex.ch ------------------------------------------------

    /// Is this INITEX?
    pub fn ini_version(&mut self) -> bool {
        run().ini
    }

    /// Whether `initialize` sets up INITEX's table entries (tex.ch [1.8],
    /// "init...tini is dynamic"): in INITEX only, as web2c's production
    /// runs skip them and take every entry from the format. Verification
    /// only: `FLASHTEX_INITEX_TABLES=1` sets them up in a production run
    /// too, which the format load then overwrites (`FLASHTEX_LOADED_STATE`
    /// shows the state after it is the same).
    pub fn initex_tables(&mut self) -> bool {
        run().ini || std::env::var_os("FLASHTEX_INITEX_TABLES").is_some_and(|v| v == "1")
    }

    /// Was `-etex` given?
    pub fn etex_p(&mut self) -> bool {
        run().etex
    }

    /// The default format's name, on the terminal.
    pub fn wterm_dump_name(&mut self) {
        let d = run().dump_name;
        wr_str(&mut self.term_out, &d);
    }

    /// The default format's file name into `name_of_file`.
    pub fn pack_default_format_name(&mut self) {
        let name = default_format_file();
        let b = name.as_bytes().to_vec();
        self.set_name_of_file(&b);
    }

    /// `fputs(name_of_file + 1, stdout)`.
    pub fn wterm_name_of_file(&mut self) {
        let n = self.raw_file_name();
        wr_str(&mut self.term_out, &n);
    }

    /// `fputs(TEX_format_default + 1, stdout)`.
    pub fn wterm_format_default(&mut self) {
        wr_str(&mut self.term_out, &default_format_file());
    }

    // ---- changes/filenames.ch ---------------------------------------------

    /// tex.ch's `texmf_yesno('log_openout')`.
    pub fn texmf_yesno_log_openout(&mut self) -> bool {
        texmf_yesno("log_openout")
    }

    /// tex.ch [29.530]'s `print_c_string(prompt_file_name_help_msg)`.
    pub fn print_prompt_file_name_help_msg(&mut self) {
        let msg: &[u8] = if cfg!(windows) {
            b"(Press Enter to retry, or Control-Z to exit"
        } else {
            b"(Press Enter to retry, or Control-D to exit"
        };
        for &c in msg {
            self.print_char(c as i32);
        }
    }

    /// texmfmp.c's `makefullnamestring`: the full name of the file opened
    /// last, or the empty string.
    pub fn make_full_name_string(&mut self) -> i32 {
        let full = self.host.full_name_of_file.clone().unwrap_or_default();
        self.make_string_utf8(full.as_bytes())
    }

    /// texmfmp.c's `maketexstring` for XeTeX: a C string (UTF-8) as a new
    /// pool string of UTF-16 code units; `""` for an empty one.
    pub fn make_string_utf8(&mut self, s: &[u8]) -> i32 {
        if s.is_empty() {
            return self.empty_string();
        }
        // texmfmp.h's `checkpoolpointer(poolptr, len)`, with the C string's
        // length in bytes: no TeX error, the message on stderr and
        // `exit(1)` (TeX Live 2026's xetex: `string pool overflow [6250000
        // bytes]`, nothing in a log, exit status 1).
        let pool_size = crate::generated::consts::pool_size;
        if self.pool_ptr as usize + s.len() >= pool_size as usize {
            eprint!("\nstring pool overflow [{pool_size} bytes]\n");
            exit_process(self, 1);
        }
        for c in decode_utf8_lenient(s) {
            if c > 0xffff {
                let r = c - 0x10000;
                self.str_pool[self.pool_ptr as usize] = (0xd800 + r / 0x400) as i32;
                self.pool_ptr += 1;
                self.str_pool[self.pool_ptr as usize] = (0xdc00 + r % 0x400) as i32;
            } else {
                self.str_pool[self.pool_ptr as usize] = c as i32;
            }
            self.pool_ptr += 1;
        }
        self.make_string()
    }

    /// The pool's empty string `""` (`getnullstr`): the first string after
    /// the single-character ones whose length is 0.
    fn empty_string(&self) -> i32 {
        let base = 65536;
        let mut s = base;
        while s < self.str_ptr {
            let k = (s - base) as usize;
            if self.str_start[k + 1] == self.str_start[k] {
                return s;
            }
            s += 1;
        }
        s
    }

    // ---- changes/web2c-run.ch ---------------------------------------------

    pub fn setup_bound_vars(&mut self) {
        self.error_line = setup_bound_var("error_line", 79);
        self.half_error_line = setup_bound_var("half_error_line", 50);
        self.max_print_line = setup_bound_var("max_print_line", 79);
        self.expand_depth = setup_bound_var("expand_depth", 10000);
    }
    pub fn web2c_interaction_option(&mut self) -> i32 {
        run().interaction_option
    }
    pub fn web2c_file_line_error_style_p(&mut self) -> bool {
        run().file_line_error
    }
    pub fn web2c_halt_on_error_p(&mut self) -> bool {
        run().halt_on_error
    }
    pub fn web2c_parse_first_line_p(&mut self) -> bool {
        run().parse_first_line
    }
    pub fn web2c_dump_line(&mut self) -> bool {
        run().dump_line
    }
    pub fn web2c_eight_bit_p(&mut self) -> bool {
        run().eight_bit
    }
    pub fn web2c_translate_filename_p(&mut self) -> bool {
        run().translate_filename.is_some()
    }
    pub fn web2c_shellenabledp(&mut self) -> bool {
        run().shell_enabled
    }
    pub fn web2c_restrictedshell(&mut self) -> bool {
        run().restricted_shell
    }
    pub fn web2c_no_pdf_output(&mut self) -> bool {
        self.host.no_pdf.0
    }
    pub fn wterm_version_string(&mut self) {
        wr_str(&mut self.term_out, WEB2C_VERSION);
    }
    pub fn wlog_version_string(&mut self) {
        wr_str(&mut self.log_file, WEB2C_VERSION);
    }
    /// The TCX file's name, which XeTeX ignores (`-translate-file`).
    pub fn wlog_translate_filename(&mut self) {
        if let Some(t) = run().translate_filename {
            wr_str(&mut self.log_file, &t);
        }
    }
    pub fn wterm_translate_filename(&mut self) {
        if let Some(t) = run().translate_filename {
            wr_str(&mut self.term_out, &t);
        }
    }
    /// tex.ch's `do_final_end`.
    pub fn do_final_end(&mut self) {
        final_end(self)
    }
    /// texmfmp.c's `getjobname`: `-jobname`, else `s`.
    pub fn get_job_name(&mut self, s: i32) -> i32 {
        match run().job_name {
            Some(j) => self.make_string_utf8(j.as_bytes()),
            None => s,
        }
    }
    /// `recorder_change_filename(name_of_file)`: with `-recorder`, the
    /// `.fls` the first file opened started (`xetex<pid>.fls`) takes the
    /// job's name when the log file opens.
    pub fn recorder_change_filename(&mut self) {
        let n = self.raw_file_name();
        flashtex_engine::system::recorder_rename(&n);
    }
    /// tex.ch's `tex_input_type`.
    pub fn set_tex_input_type(&mut self, input: bool) {
        self.host.tex_input_type = input;
    }
    /// kpathsea's `kpse_in_name_ok` (texmf.cnf's `openin_any`).
    pub fn kpse_in_name_ok(&mut self) -> bool {
        let n = self.raw_file_name();
        name_ok(&n, "openin_any", 'a')
    }
    /// kpathsea's `kpse_out_name_ok` (texmf.cnf's `openout_any`), asked of
    /// the run's kpathsea instance, as the pdfTeX engine asks it; a refusal
    /// is kpathsea's message on stderr after `argv[0]` as given:
    /// `/path/xetex: Not writing to ../x.tex (openout_any = p; no extended
    /// check).` (tex-file.c, #2453).
    pub fn kpse_out_name_ok(&mut self) -> bool {
        let n = self.raw_file_name();
        if flashtex_engine::system::out_name_ok_silent(&n) {
            return true;
        }
        let choice = texmf_var("openout_any").unwrap_or_else(|| "p".into());
        eprint!(
            "\n{}: Not writing to {} (openout_any = {}; no extended check).\n",
            invocation_name(),
            n,
            choice
        );
        false
    }
    /// `-output-comment` (texmfmp.c truncates it to 255 bytes), or -1.
    pub fn output_comment_length(&mut self) -> i32 {
        match run().output_comment {
            Some(c) => c.len().min(255) as i32,
            None => -1,
        }
    }
    pub fn output_comment_byte(&mut self, k: i32) -> i32 {
        run()
            .output_comment
            .as_ref()
            .and_then(|c| c.get(k as usize).copied())
            .unwrap_or(0) as i32
    }
    /// texmfmp.c's `runsystem` on `str_pool[s..s+l-1]`, made UTF-8 as
    /// xetex.ch's `append_to_name` makes it.
    pub fn runsystem(&mut self, s: i32, l: i32) -> i32 {
        let units: Vec<i32> = (s..s + l).map(|k| self.str_pool[k as usize]).collect();
        let cmd = utf16_to_name(&units);
        flashtex_engine::system::runsystem(&cmd)
    }
    /// texmfmp.c's `calledit` (tex.ch [51.1333]), after `E` at an error
    /// prompt: the editor command of `TEXEDIT` run as the pdfTeX engine runs
    /// it (`flashtex_engine::system::run_editor`), then the program ends
    /// with status 1. Its `%s` is `Xchr(filename[i])` for each UTF-16 unit
    /// of the name, and xetex.h's `Xchr(x)` is `x` stored in a `char`: the
    /// unit's low byte (`é日.tex` gives the bytes E9 E5 `.tex`, as TeX
    /// Live's XeTeX does). The input files are only read; the process ends.
    pub fn call_edit(&mut self, s: i32, l: i32, n: i32) {
        let name: Vec<u8> = (s..s + l)
            .map(|k| self.str_pool[k as usize] as u8)
            .collect();
        flashtex_engine::system::run_editor(&name, n);
        exit_process(self, 1)
    }
}

/// `TEX_format_default`: `dump_name`, with `.fmt` added unless it is there.
fn default_format_file() -> String {
    let d = run().dump_name;
    if d.len() > 4 && d[d.len() - 4..].eq_ignore_ascii_case(".fmt") {
        d
    } else {
        format!("{d}.fmt")
    }
}

/// kpathsea's `kpathsea_name_ok`: `a` (any) allows everything; `r`
/// (restricted) refuses dot files; `p` (paranoid) also refuses absolute
/// names and `..` components, except an absolute name inside `TEXMFOUTPUT`.
fn name_ok(name: &str, var: &str, default: char) -> bool {
    let level = texmf_var(var)
        .and_then(|v| v.chars().next())
        .unwrap_or(default);
    if matches!(level, 'a' | 'y' | '1') {
        return true;
    }
    let base = name.rsplit('/').next().unwrap_or(name);
    if base.starts_with('.') && base != "." && base != ".." && !name.ends_with(".tex") {
        return false;
    }
    if matches!(level, 'p') {
        if name.starts_with('/') {
            if let Some(out) = texmf_var("TEXMFOUTPUT").filter(|v| !v.is_empty()) {
                if name.starts_with(&out) {
                    return true;
                }
            }
            return false;
        }
        if name.split('/').any(|c| c == "..") {
            return false;
        }
    }
    true
}

/// The UTF-8 command line as texmfmp.c's `topenin` reads it: the
/// arguments, each followed by a space, trailing spaces, CRs and LFs
/// removed by `init_terminal`.
pub fn command_line(args: &[String]) -> Vec<u8> {
    let mut line: Vec<u8> = vec![];
    for a in args {
        line.extend_from_slice(a.as_bytes());
        line.push(b' ');
    }
    line
}

/// The bytes of pool string `s` as UTF-8 (texmfmp.c's XeTeX
/// `gettexstring`): a string below 65536 is empty.
pub fn tex_string_utf8(g: &Globals, s: i32) -> Vec<u8> {
    if s < 65536 {
        return vec![];
    }
    let k = (s - 65536) as usize;
    let (a, b) = (g.str_start[k] as usize, g.str_start[k + 1] as usize);
    let mut out = vec![];
    let mut i = a;
    while i < b {
        let mut c = g.str_pool[i] as u32;
        if (0xD800..=0xDBFF).contains(&c) {
            i += 1;
            let lo = if i < b { g.str_pool[i] as u32 } else { 0 };
            if (0xDC00..=0xDFFF).contains(&lo) {
                c = 0x10000 + (c - 0xD800) * 0x400 + lo - 0xDC00;
            } else {
                c = 0xFFFD;
            }
        }
        let ch = char::from_u32(c).unwrap_or('\u{FFFD}');
        let mut tmp = [0u8; 4];
        out.extend_from_slice(ch.encode_utf8(&mut tmp).as_bytes());
        i += 1;
    }
    out
}

/// The routine reading lines of a file for `input_ln`, kept for the
/// readers that are not XeTeX's (none in phase S0).
#[allow(dead_code)]
fn read_line(r: &mut impl BufRead, line: &mut Vec<u8>) -> bool {
    line.clear();
    r.read_until(b'\n', line).map(|n| n > 0).unwrap_or(false)
}
