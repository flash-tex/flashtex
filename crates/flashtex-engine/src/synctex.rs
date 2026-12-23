//! SyncTeX's controller: TeX Live 2026's `texk/web2c/synctexdir/synctex.c`
//! (SyncTeX version 1), ported routine by routine.
//!
//! The routines are the provided methods of [`Engine`], whose required
//! methods are what synctex.c reads of its engine through `synctex-pdftex.h`
//! or `synctex-xetex.h`: this crate's `Globals` implements it below, and the
//! XeTeX engine's (crates/flashtex-xetex/src/synctex.rs) as XeTeX's header
//! says (the tag and line in one word, `Output:xdv` or `pdf`).
//!
//! `changes/synctex.ch` calls these routines where TeX Live's synctex-*.ch
//! files call synctex.c: as a file is opened (`synctex_start_input`), as a
//! page or form ships out (`synctex_sheet`, `synctex_pdfxform` and their
//! ends), as `pdf_hlist_out`/`pdf_vlist_out` (and the DVI `hlist_out` and
//! `vlist_out`) output a box, a void box, a kern, a math node, a rule or a
//! glue, after each run of characters (`synctex_current`), and at the end of
//! the run (`synctex_terminate`). They write `JOBNAME.synctex(busy)` (gzip
//! unless `-synctex` is negative) and rename it `JOBNAME.synctex.gz` or
//! `JOBNAME.synctex` at the end, as synctex.c does, record for record; the
//! only thing they write into TeX's state is `\synctex` itself (the command
//! line's value, `_synctex_read_command_line_option`) and, under
//! `-synctex=0`, the file tag `synctex_start_input` would not have given.
//!
//! The file tags are the generated code's (`synctex_tag_counter`,
//! changes/synctex.ch), which counts every file `start_input` opens as
//! synctex.c's static counter does whenever SyncTeX is not off.
//!
//! What synctex.c gets from texmfmp.c is re-specified here: the option
//! (`-synctex=N`, `system::Run::synctex`; `SYNCTEX_NO_OPTION` is `None`),
//! `generic_synctex_get_current_name` (the full name of the file opened
//! last, made absolute with the working directory) and `output_directory`.
//! Its `printf`s go to the terminal as C's `printf` does, beside TeX's own
//! output (`Engine::st_printf`).
//!
//! In a resident host (the app's incremental engine, `Engine::st_resident`)
//! no file is ever opened: a run there is restarted from checkpoints, which
//! a file written as pages ship out cannot follow. The host maps positions
//! through the display list instead (docs/protocol/display-list-v3.md).
//! Its sheet and form hooks turn the controller off without trying to open
//! the file (`st_resident_off`).
//! There every file keeps the tag it was numbered with, as without
//! `-synctex`, because the line-shift journal tells files apart by tag.
//!
//! synctex.c is MIT-licensed (Copyright (c) 2008-2017 Jérôme Laurens); this
//! port is GPL-2.0-or-later with the rest of the crate.

#![allow(non_upper_case_globals)]

use crate::generated::consts::{
    box_node_size, depth_offset, glue_node, height_offset, int_base, kern_node, medium_node_size,
    rule_node, rule_node_size, synctex_code, synctex_is_off, width_offset,
};
use crate::generated::Globals;
use crate::system;
use flashtex_runtime::zlib::{ZStream, Z_FINISH, Z_NO_FLUSH, Z_OK};
use std::cell::RefCell;
use std::fs::File;
use std::io::Write;

const SYNCTEX_VERSION: i32 = 1;
const SUFFIX: &str = ".synctex";
const SUFFIX_GZ: &str = ".gz";
const SUFFIX_BUSY: &str = "(busy)";

/// `\synctex`'s location in `eqtb` (`synctexoffset`).
const SYNCTEX_LOC: usize = (int_base + synctex_code) as usize;

/// The `.synctex` file: plain (`fopen`/`fprintf`) or gzip (`gzopen`/`gzprintf`).
enum Out {
    Plain(std::io::BufWriter<File>),
    Gz(Gz),
}

/// zlib's `gzFile` for writing, as much of it as synctex.c uses.
struct Gz {
    file: File,
    z: Box<ZStream>,
    inbuf: Vec<u8>,
    outbuf: Vec<u8>,
}

impl Gz {
    fn open(path: &str) -> Option<Gz> {
        let file = File::create(path).ok()?;
        let mut z = ZStream::new();
        // gzopen's "wb": Z_DEFAULT_COMPRESSION.
        if z.deflate_init_gzip(-1) != Z_OK {
            return None;
        }
        Some(Gz {
            file,
            z,
            inbuf: Vec::with_capacity(1 << 15),
            outbuf: vec![0; 1 << 15],
        })
    }

    fn write(&mut self, b: &[u8]) -> bool {
        self.inbuf.extend_from_slice(b);
        if self.inbuf.len() >= 1 << 15 {
            return self.deflate(Z_NO_FLUSH);
        }
        true
    }

    fn deflate(&mut self, flush: i32) -> bool {
        let input = std::mem::take(&mut self.inbuf);
        self.z.next_in = input.as_ptr();
        self.z.avail_in = input.len() as u32;
        loop {
            self.z.next_out = self.outbuf.as_mut_ptr();
            self.z.avail_out = self.outbuf.len() as u32;
            let r = self.z.deflate(flush);
            let n = self.outbuf.len() - self.z.avail_out as usize;
            if self.file.write_all(&self.outbuf[..n]).is_err() {
                return false;
            }
            if r < 0 && r != -5 {
                return false;
            }
            let done = if flush == Z_FINISH {
                r == flashtex_runtime::zlib::Z_STREAM_END
            } else {
                self.z.avail_in == 0 && self.z.avail_out != 0
            };
            if done {
                break;
            }
        }
        self.inbuf = input;
        self.inbuf.clear();
        true
    }

    fn close(mut self) {
        self.deflate(Z_FINISH);
        self.z.deflate_end();
    }
}

impl Out {
    /// `SYNCTEX_fprintf`: the number of bytes written, or 0 on an error.
    fn put(&mut self, s: &[u8]) -> i32 {
        let ok = match self {
            Out::Plain(w) => w.write_all(s).is_ok(),
            Out::Gz(g) => g.write(s),
        };
        if ok {
            s.len() as i32
        } else {
            0
        }
    }

    fn close(self) {
        match self {
            Out::Plain(mut w) => {
                let _ = w.flush();
            }
            Out::Gz(g) => g.close(),
        }
    }
}

/// synctex.c's `synctex_ctxt` (opaque outside this module).
pub struct Ctxt {
    file: Option<Out>,
    busy_name: Option<String>,
    root_name: Option<String>,
    count: i32,
    node: i32,
    /// `recorder`: pdfTeX's only one is `synctex_record_node_kern`.
    recorder: bool,
    tag: i32,
    line: i32,
    curh: i32,
    curv: i32,
    magnification: i32,
    unit: i32,
    total_length: i32,
    options: i32,
    lastv: i32,
    form_depth: i32,
    option_read: bool,
    content_ready: bool,
    off: bool,
    no_gz: bool,
    not_void: bool,
    warn: bool,
    quoted: bool,
    output_p: bool,
    /// texmfmp.c's `synctexoption` (`None`: `SYNCTEX_NO_OPTION`).
    option: Option<i32>,
}

impl Ctxt {
    const fn new() -> Ctxt {
        Ctxt {
            file: None,
            busy_name: None,
            root_name: None,
            count: 0,
            node: 0,
            recorder: false,
            tag: 0,
            line: 0,
            curh: 0,
            curv: 0,
            magnification: 0,
            unit: 0,
            total_length: 0,
            options: 0,
            lastv: -1,
            form_depth: 0,
            option_read: false,
            content_ready: false,
            off: false,
            no_gz: false,
            not_void: false,
            warn: false,
            quoted: false,
            output_p: false,
            option: None,
        }
    }

    fn put(&mut self, s: String) -> i32 {
        self.put_bytes(s.as_bytes())
    }

    fn put_bytes(&mut self, s: &[u8]) -> i32 {
        match self.file.as_mut() {
            Some(f) => f.put(s),
            None => 0,
        }
    }

    /// `SYNCTEX_NO_GZ_AUX_NAME`.
    fn no_gz_aux_name(&self) -> bool {
        self.no_gz || (self.options & 2) != 0
    }

    /// `SYNCTEX_WITH_FORMS`.
    fn with_forms(&self) -> bool {
        (self.options & 4) != 0
    }

    /// `SYNCTEX_H_COMPRESS`.
    fn h_compress(&self) -> bool {
        (self.options & 8) != 0
    }

    /// `SYNCTEX_SHOULD_COMPRESS_V`.
    fn should_compress_v(&self) -> bool {
        self.h_compress() && self.lastv == self.curv
    }

    /// `SYNCTEX_RECORD_LEN_AND_RETURN`: false when the record failed (the
    /// caller aborts).
    fn record_len(&mut self, len: i32) -> bool {
        if len > 0 {
            self.total_length += len;
            self.count += 1;
            true
        } else {
            false
        }
    }
}

thread_local! {
    static CTXT: RefCell<Ctxt> = const { RefCell::new(Ctxt::new()) };
}

fn with<R>(f: impl FnOnce(&mut Ctxt) -> R) -> R {
    CTXT.with(|c| f(&mut c.borrow_mut()))
}

/// `kpse_absolute_p(name, false)`.
fn absolute(name: &str) -> bool {
    name.starts_with('/')
}

/// What synctex.c reads of the engine (its `SYNCTEX_*` macros and the
/// engine header, `synctex-pdftex.h` or `synctex-xetex.h`), and the
/// controller itself as provided methods: the generated code of each engine
/// calls them through its own `synctex_*` routines.
pub trait Engine {
    /// XeTeX: no quotes taken off the job name (synctex.c's `XeTeX` branches).
    const XETEX: bool;
    /// `box_node_size`, `rule_node_size`, `medium_node_size`.
    const BOX: i32;
    const RULE: i32;
    const MEDIUM: i32;
    /// `mem[p].cint`.
    fn st_int(&self, p: i32) -> i32;
    /// `SYNCTEX_TYPE(p)`.
    fn st_type(&self, p: i32) -> i32;
    /// `SYNCTEX_TAG_MODEL(p, TYPE)` for a node of `size` words.
    fn st_tag(&self, p: i32, size: i32) -> i32;
    /// `SYNCTEX_LINE_MODEL(p, TYPE)`.
    fn st_line(&self, p: i32, size: i32) -> i32;
    /// `SYNCTEX_VALUE`.
    fn synctex_value(&self) -> i32;
    fn set_synctex_value(&mut self, v: i32);
    /// `SYNCTEX_CURH`, `SYNCTEX_CURV`.
    fn st_cur_h(&self) -> i32;
    fn st_cur_v(&self) -> i32;
    /// `SYNCTEX_RULE_WD`, `_HT`, `_DP`.
    fn st_rule(&self) -> (i32, i32, i32);
    /// `SYNCTEX_GET_TOTAL_PAGES()`.
    fn st_total_pages(&self) -> i32;
    /// `SYNCTEX_PDF_CUR_FORM` (0 where there are no forms).
    fn st_cur_form(&self) -> i32;
    /// `SYNCTEX_interaction`.
    fn st_interaction(&self) -> i32;
    /// `SYNCTEX_OFFSET_IS_PDF`.
    fn st_offset_is_pdf(&self) -> bool;
    /// `SYNCTEX_OUTPUT`.
    fn st_output_name(&self) -> &'static str;
    /// `SYNCTEX_GET_JOB_NAME()`, `SYNCTEX_GET_LOG_NAME()`.
    fn st_job_name(&self) -> String;
    fn st_log_name(&self) -> String;
    /// texmfmp.c's `fullnameoffile`.
    fn st_full_name(&self) -> Option<String>;
    /// `SYNCTEX_CURRENT_TAG`.
    fn st_cur_tag(&self) -> i32;
    /// Once the controller is off synctex.c gives the file no tag: the level
    /// keeps its parent's and the engine's counter goes back.
    fn st_untag(&mut self);
    /// A resident host: no file (see the module documentation).
    fn st_resident(&self) -> bool;
    /// C's `printf`, beside the engine's own terminal output.
    fn st_printf(&mut self, s: &str);

    /// The `SYNCTEX_IGNORE` of the box messages: off, `\synctex=0`, no file,
    /// or inside a form without the forms option.
    fn st_ignore(&self, c: &Ctxt) -> bool {
        c.off
            || self.synctex_value() == 0
            || c.file.is_none()
            || (c.form_depth > 0 && !c.with_forms())
    }

    /// The `SYNCTEX_IGNORE(NODE,TYPE)` of the rule, glue and kern messages.
    fn st_ignore_node(&self, c: &Ctxt, p: i32, size: i32) -> bool {
        c.off
            || self.synctex_value() == 0
            || 0 >= self.st_tag(p, size)
            || 0 >= self.st_line(p, size)
    }

    /// `SYNCTEX_CONTEXT_DID_CHANGE(p, TYPE)`.
    fn st_context_did_change(&self, c: &Ctxt, p: i32, size: i32) -> bool {
        c.node == 0 || self.st_tag(p, size) != c.tag || self.st_line(p, size) != c.line
    }

    /// The working file is forgotten: a new run (`synctex_ctxt`'s initial
    /// value, which each run of the C program starts from).
    fn synctex_reset(&mut self) {
        with(|c| {
            if let Some(f) = c.file.take() {
                f.close();
            }
            *c = Ctxt::new();
            c.option = system::run().synctex;
        });
    }

    /// `_synctex_read_command_line_option`.
    fn st_read_command_line_option(&mut self, c: &mut Ctxt) {
        if c.option_read {
            return;
        }
        match c.option {
            None => self.set_synctex_value(0),
            Some(0) => {
                c.off = true;
                self.set_synctex_value(0);
            }
            Some(mut o) => {
                if o < 0 {
                    c.no_gz = true;
                    c.options = o.wrapping_neg();
                } else {
                    c.no_gz = false;
                    c.options = o;
                }
                o |= 1;
                c.option = Some(o);
                self.set_synctex_value(o);
            }
        }
        c.option_read = true;
    }

    /// `synctexinitcommand`.
    fn synctex_init_command(&mut self) {
        with(|c| self.st_read_command_line_option(c));
    }

    /// `synctexabort`.
    fn synctex_abort(&mut self, _log_opened: bool) {
        with(st_abort);
    }

    /// `synctex_dot_open`.
    fn st_dot_open(&mut self, c: &mut Ctxt) -> bool {
        if c.off || self.synctex_value() == 0 {
            return false;
        }
        if c.file.is_some() {
            return true;
        }
        self.st_read_command_line_option(c);
        let mut tmp = self.st_job_name();
        if !tmp.is_empty() && !self.st_resident() {
            let mut busy = String::new();
            if let Some(dir) = system::output_directory() {
                if !absolute(&tmp) {
                    c.output_p = true;
                    busy.push_str(&dir);
                    busy.push('/');
                }
            }
            if !Self::XETEX && tmp.len() > 1 && tmp.starts_with('"') && tmp.ends_with('"') {
                c.quoted = true;
                tmp.pop();
                busy.push_str(&tmp[1..]);
            } else {
                c.quoted = false;
                busy.push_str(&tmp);
            }
            busy.push_str(SUFFIX);
            busy.push_str(SUFFIX_BUSY);
            c.file = if c.no_gz {
                File::create(&busy)
                    .ok()
                    .map(|f| Out::Plain(std::io::BufWriter::new(f)))
            } else {
                Gz::open(&busy).map(Out::Gz)
            };
            if c.file.is_some() {
                if st_record_preamble(c) {
                    if c.magnification == 0 {
                        c.magnification = 1000;
                    }
                    c.unit = 1;
                    c.busy_name = Some(busy);
                    if let Some(root) = c.root_name.take() {
                        st_record_input(c, 1, &root);
                    }
                    c.count = 0;
                    return c.file.is_some();
                } else {
                    self.st_printf(&format!(
                        "\nSyncTeX warning: no synchronization, problem with {busy}\n"
                    ));
                }
            }
        } else if tmp.is_empty() {
            self.st_printf("\nSyncTeX information: no synchronization with keyboard input\n");
        }
        st_abort(c);
        false
    }

    /// `synctex_prepare_content`.
    fn st_prepare_content(&mut self, c: &mut Ctxt) -> bool {
        if c.content_ready {
            return c.file.is_some();
        }
        if self.st_dot_open(c) && self.st_record_settings(c) && st_record_content(c) {
            c.content_ready = true;
            return c.file.is_some();
        }
        st_abort(c);
        false
    }

    /// `generic_synctex_get_current_name` (texmfmp.c).
    fn st_current_name(&self) -> String {
        let Some(full) = self.st_full_name() else {
            return String::new();
        };
        if full.is_empty() || absolute(&full) {
            return full;
        }
        match std::env::current_dir() {
            Ok(d) => format!("{}/{}", d.to_string_lossy(), full),
            Err(_) => full,
        }
    }

    /// `synctexstartinput`, after changes/synctex.ch has given the file the
    /// next tag (synctex.c's own counter, which counts as ours does unless
    /// SyncTeX is off).
    fn synctex_start_input(&mut self) {
        if self.st_resident() {
            // No file, and every file keeps the tag changes/synctex.ch gave
            // it, even after an abort: the line-shift journal tells files
            // apart by their tags (src/lineshift.rs).
            return;
        }
        with(|c| {
            self.st_read_command_line_option(c);
            if c.off {
                // synctex.c gives no tag: the level keeps the one it was
                // opened with (its parent's), and the counter stays.
                self.st_untag();
                return;
            }
            let tag = self.st_cur_tag();
            if tag == 1 {
                let mut root = self.st_current_name();
                if root.is_empty() {
                    root = "texput".into();
                }
                c.root_name = Some(root);
                return;
            }
            if c.file.is_some() || self.st_dot_open(c) {
                let name = self.st_current_name();
                st_record_input(c, tag, &name);
            }
        });
    }

    /// `synctexterminate`.
    fn synctex_terminate(&mut self, log_opened: bool) {
        let log_name = if log_opened {
            Some(self.st_log_name())
        } else {
            None
        };
        let job_name = self.st_job_name();
        let interaction = self.st_interaction();
        with(|c| {
            if let Some(tmp) = log_name {
                let mut real = tmp;
                if let Some(dot) = real.rfind('.') {
                    real.truncate(dot);
                }
                real.push_str(SUFFIX);
                if !c.no_gz {
                    let _ = std::fs::remove_file(&real);
                    if !c.no_gz_aux_name() {
                        real.push_str(SUFFIX_GZ);
                    }
                }
                if let Err(e) = std::fs::remove_file(&real) {
                    if e.kind() == std::io::ErrorKind::PermissionDenied {
                        eprintln!("SyncTeX: Can't remove {real} (file is open or read only)");
                    }
                }
                if c.file.is_some() {
                    let busy = c.busy_name.clone().unwrap_or_default();
                    if c.not_void {
                        st_record_postamble(c);
                        if let Some(f) = c.file.take() {
                            f.close();
                        }
                        if std::fs::rename(&busy, &real).is_ok() {
                            if interaction > 0 {
                                self.st_printf(&if c.quoted {
                                    format!("\nSyncTeX written on \"{real}\"")
                                } else {
                                    format!("\nSyncTeX written on {real}.")
                                });
                            }
                        } else {
                            eprintln!("SyncTeX: Can't rename {busy} to {real}");
                            let _ = std::fs::remove_file(&busy);
                        }
                    } else {
                        if let Some(f) = c.file.take() {
                            f.close();
                        }
                        let _ = std::fs::remove_file(&busy);
                    }
                }
                if c.no_gz || c.no_gz_aux_name() {
                    real.push_str(SUFFIX_GZ);
                    let _ = std::fs::remove_file(&real);
                }
            } else {
                let mut real = if !Self::XETEX && job_name.len() > 1 && job_name.starts_with('"') {
                    let mut s = job_name[1..].to_string();
                    if s.ends_with('"') {
                        s.pop();
                    }
                    s
                } else {
                    job_name
                };
                real.push_str(SUFFIX);
                let _ = std::fs::remove_file(&real);
                real.push_str(SUFFIX_GZ);
                let _ = std::fs::remove_file(&real);
                if let Some(f) = c.file.take() {
                    f.close();
                    if let Some(b) = &c.busy_name {
                        let _ = std::fs::remove_file(b);
                    }
                }
            }
            c.busy_name = None;
            st_abort(c);
        });
    }

    /// `synctexsheet`.
    fn synctex_sheet(&mut self, mag: i32) {
        if self.st_resident() {
            st_resident_off();
            return;
        }
        with(|c| {
            if c.off {
                if self.synctex_value() != 0 && !c.warn {
                    c.warn = true;
                    self.st_printf("\nSyncTeX warning: Synchronization was disabled from\nthe command line with -synctex=0\nChanging the value of \\synctex has no effect.");
                }
                return;
            }
            if self.st_total_pages() == 0 && mag > 0 {
                c.magnification = mag;
            }
            if self.st_prepare_content(c) {
                st_record_sheet(c, self.st_total_pages() + 1);
            }
        });
    }

    /// `synctexteehs`.
    fn synctex_teehs(&mut self) {
        with(|c| {
            if c.off || c.file.is_none() {
                return;
            }
            st_record_teehs(c, self.st_total_pages());
        });
    }

    /// `synctexpdfxform`.
    fn synctex_pdfxform(&mut self, _p: i32) {
        if self.st_resident() {
            st_resident_off();
            return;
        }
        with(|c| {
            if c.off {
                if self.synctex_value() != 0 && !c.warn {
                    c.warn = true;
                    self.st_printf("\nSyncTeX warning: Synchronization was disabled from\nthe command line with -synctex=0\nChanging the value of \\synctex has no effect.");
                }
                return;
            }
            if self.st_prepare_content(c) {
                // synctex_record_pdfxform
                if self.st_ignore(c) {
                    return;
                }
                c.form_depth += 1;
                if c.with_forms() {
                    let len = c.put(format!("<{}\n", self.st_cur_form()));
                    if !c.record_len(len) {
                        st_abort(c);
                    }
                }
            }
        });
    }

    /// `synctexmrofxfdp`.
    fn synctex_mrofxfdp(&mut self) {
        with(|c| {
            if c.file.is_none() {
                return;
            }
            // synctex_record_mrofxfdp
            if st_record_anchor(c) {
                c.form_depth -= 1;
                if !c.with_forms() {
                    return;
                }
                let len = c.put(">\n".into());
                if c.record_len(len) {
                    return;
                }
            }
            st_abort(c);
        });
    }

    /// `synctexpdfrefxform`.
    fn synctex_pdfrefxform(&mut self, objnum: i32) {
        with(|c| {
            if c.file.is_none() {
                return;
            }
            // synctex_record_node_pdfrefxform
            c.curh = self.st_cur_h();
            c.curv = self.st_cur_v();
            if self.st_ignore(c) {
                return;
            }
            let unit = c.unit;
            let len = if c.should_compress_v() {
                c.put(format!("f{}:{},=\n", objnum, self.st_cur_h() / unit))
            } else {
                let l = c.put(format!(
                    "f{}:{},{}\n",
                    objnum,
                    self.st_cur_h() / unit,
                    self.st_cur_v() / unit
                ));
                c.lastv = self.st_cur_v();
                l
            };
            if !c.record_len(len) {
                st_abort(c);
            }
        });
    }

    /// `synctexvlist`.
    fn synctex_vlist(&mut self, this_box: i32) {
        if self.synctex_value() == 0 {
            return; // every one of its ignore tests starts with `!SYNCTEX_VALUE`
        }
        with(|c| {
            if self.st_ignore(c) {
                return;
            }
            c.node = this_box;
            c.recorder = false;
            c.tag = self.st_tag(this_box, Self::BOX);
            c.line = self.st_line(this_box, Self::BOX);
            c.curh = self.st_cur_h();
            c.curv = self.st_cur_v();
            c.not_void = true;
            self.st_record_box(c, '[', this_box);
        });
    }

    /// `synctextsilv`.
    fn synctex_tsilv(&mut self, this_box: i32) {
        if self.synctex_value() == 0 {
            return; // every one of its ignore tests starts with `!SYNCTEX_VALUE`
        }
        with(|c| {
            if self.st_ignore(c) {
                return;
            }
            c.node = this_box;
            c.tag = self.st_tag(this_box, Self::BOX);
            c.line = self.st_line(this_box, Self::BOX);
            c.curh = self.st_cur_h();
            c.curv = self.st_cur_v();
            c.recorder = false;
            let len = c.put("]\n".into());
            if !c.record_len(len) {
                st_abort(c);
            }
        });
    }

    /// `synctexvoidvlist`.
    fn synctex_void_vlist(&mut self, p: i32, _this_box: i32) {
        if self.synctex_value() == 0 {
            return; // every one of its ignore tests starts with `!SYNCTEX_VALUE`
        }
        with(|c| {
            if self.st_ignore(c) {
                return;
            }
            c.node = p;
            c.tag = self.st_tag(p, Self::BOX);
            c.line = self.st_line(p, Self::BOX);
            c.curh = self.st_cur_h();
            c.curv = self.st_cur_v();
            c.recorder = false;
            self.st_record_box(c, 'v', p);
        });
    }

    /// `synctexhlist`.
    fn synctex_hlist(&mut self, this_box: i32) {
        if self.synctex_value() == 0 {
            return; // every one of its ignore tests starts with `!SYNCTEX_VALUE`
        }
        with(|c| {
            if self.st_ignore(c) {
                return;
            }
            c.node = this_box;
            c.tag = self.st_tag(this_box, Self::BOX);
            c.line = self.st_line(this_box, Self::BOX);
            c.curh = self.st_cur_h();
            c.curv = self.st_cur_v();
            c.recorder = false;
            c.not_void = true;
            self.st_record_box(c, '(', this_box);
        });
    }

    /// `synctextsilh`.
    fn synctex_tsilh(&mut self, this_box: i32) {
        if self.synctex_value() == 0 {
            return; // every one of its ignore tests starts with `!SYNCTEX_VALUE`
        }
        with(|c| {
            if self.st_ignore(c) {
                return;
            }
            c.node = this_box;
            c.tag = self.st_tag(this_box, Self::BOX);
            c.line = self.st_line(this_box, Self::BOX);
            c.curh = self.st_cur_h();
            c.curv = self.st_cur_v();
            c.recorder = false;
            let len = c.put(")\n".into());
            if !c.record_len(len) {
                st_abort(c);
            }
        });
    }

    /// `synctexvoidhlist`.
    fn synctex_void_hlist(&mut self, p: i32, _this_box: i32) {
        if self.synctex_value() == 0 {
            return; // every one of its ignore tests starts with `!SYNCTEX_VALUE`
        }
        with(|c| {
            if self.st_ignore(c) {
                return;
            }
            if c.recorder {
                self.st_record_kern(c, c.node);
            }
            c.node = p;
            c.tag = self.st_tag(p, Self::BOX);
            c.line = self.st_line(p, Self::BOX);
            c.curh = self.st_cur_h();
            c.curv = self.st_cur_v();
            c.recorder = false;
            self.st_record_box(c, 'h', p);
        });
    }

    /// `synctexmath`.
    fn synctex_math(&mut self, p: i32, _this_box: i32) {
        if self.synctex_value() == 0 {
            return; // every one of its ignore tests starts with `!SYNCTEX_VALUE`
        }
        with(|c| {
            if self.st_ignore(c) {
                return;
            }
            if c.recorder && self.st_context_did_change(c, p, Self::MEDIUM) {
                self.st_record_kern(c, c.node);
            }
            c.node = p;
            c.tag = self.st_tag(p, Self::MEDIUM);
            c.line = self.st_line(p, Self::MEDIUM);
            c.curh = self.st_cur_h();
            c.curv = self.st_cur_v();
            c.recorder = false;
            self.st_record_point(c, '$', p, Self::MEDIUM);
        });
    }

    /// `synctexhorizontalruleorglue`.
    fn synctex_horizontal_rule_or_glue(&mut self, p: i32, _this_box: i32) {
        if self.synctex_value() == 0 {
            return; // every one of its ignore tests starts with `!SYNCTEX_VALUE`
        }
        with(|c| {
            let t = self.st_type(p);
            let size = match t {
                rule_node => Self::RULE,
                glue_node | kern_node => Self::MEDIUM,
                _ => {
                    self.st_printf(&format!("\nSynchronize ERROR: unknown node type {t}\n"));
                    0
                }
            };
            if size != 0 && self.st_ignore_node(c, p, size) {
                return;
            }
            c.node = p;
            c.curh = self.st_cur_h();
            c.curv = self.st_cur_v();
            c.recorder = false;
            match t {
                rule_node => {
                    c.tag = self.st_tag(p, Self::RULE);
                    c.line = self.st_line(p, Self::RULE);
                    self.st_record_rule(c, p);
                }
                glue_node => {
                    c.tag = self.st_tag(p, Self::MEDIUM);
                    c.line = self.st_line(p, Self::MEDIUM);
                    self.st_record_point(c, 'g', p, Self::MEDIUM);
                }
                kern_node => {
                    c.tag = self.st_tag(p, Self::MEDIUM);
                    c.line = self.st_line(p, Self::MEDIUM);
                    self.st_record_kern(c, p);
                }
                _ => self.st_printf(&format!("\nSynchronize ERROR: unknown node type {t}\n")),
            }
        });
    }

    /// `synctexkern`.
    fn synctex_kern(&mut self, p: i32, this_box: i32) {
        if self.synctex_value() == 0 {
            return; // every one of its ignore tests starts with `!SYNCTEX_VALUE`
        }
        with(|c| {
            if self.st_ignore_node(c, p, Self::MEDIUM) {
                return;
            }
            if self.st_context_did_change(c, p, Self::MEDIUM) {
                if c.recorder {
                    self.st_record_kern(c, c.node);
                }
                if c.node == this_box {
                    // first node in the list
                    c.node = p;
                    c.tag = self.st_tag(p, Self::MEDIUM);
                    c.line = self.st_line(p, Self::MEDIUM);
                    c.recorder = true;
                } else {
                    c.node = p;
                    c.tag = self.st_tag(p, Self::MEDIUM);
                    c.line = self.st_line(p, Self::MEDIUM);
                    c.recorder = false;
                    self.st_record_kern(c, p);
                }
            } else {
                c.node = p;
                c.tag = self.st_tag(p, Self::MEDIUM);
                c.line = self.st_line(p, Self::MEDIUM);
                c.recorder = true;
            }
        });
    }

    /// `synctexcurrent`.
    fn synctex_current(&mut self) {
        if self.synctex_value() == 0 {
            return; // every one of its ignore tests starts with `!SYNCTEX_VALUE`
        }
        with(|c| {
            if c.off || self.synctex_value() == 0 || c.file.is_none() {
                return;
            }
            let unit = c.unit;
            let len = if c.should_compress_v() {
                c.put(format!(
                    "x{},{}:{},=\n",
                    c.tag,
                    c.line,
                    self.st_cur_h() / unit
                ))
            } else {
                let l = c.put(format!(
                    "x{},{}:{},{}\n",
                    c.tag,
                    c.line,
                    self.st_cur_h() / unit,
                    self.st_cur_v() / unit
                ));
                c.lastv = self.st_cur_v();
                l
            };
            if len > 0 {
                c.total_length += len;
                return;
            }
            st_abort(c);
        });
    }

    /// `synctex_record_settings`.
    fn st_record_settings(&mut self, c: &mut Ctxt) -> bool {
        if c.file.is_none() {
            return true;
        }
        let pdf = self.st_offset_is_pdf();
        let off = if pdf { 0 } else { 4736287 / c.unit };
        let len = c.put(format!(
            "Output:{}\nMagnification:{}\nUnit:{}\nX Offset:{}\nY Offset:{}\n",
            self.st_output_name(),
            c.magnification,
            c.unit,
            off,
            off
        ));
        if len > 0 {
            c.total_length += len;
            return true;
        }
        st_abort(c);
        false
    }

    /// `synctex_record_node_void_vlist`, `_vlist`, `_void_hlist`, `_hlist`:
    /// `[`, `(`, `v` or `h`, the box's tag, line, position and dimensions.
    fn st_record_box(&mut self, c: &mut Ctxt, kind: char, p: i32) {
        let unit = c.unit;
        let (tag, line) = (self.st_tag(p, Self::BOX), self.st_line(p, Self::BOX));
        let w = self.st_int(p + width_offset) / unit;
        let h = self.st_int(p + height_offset) / unit;
        let d = self.st_int(p + depth_offset) / unit;
        let len = if c.should_compress_v() {
            c.put(format!(
                "{kind}{tag},{line}:{},=:{w},{h},{d}\n",
                c.curh / unit
            ))
        } else {
            let l = c.put(format!(
                "{kind}{tag},{line}:{},{}:{w},{h},{d}\n",
                c.curh / unit,
                c.curv / unit
            ));
            c.lastv = c.curv;
            l
        };
        if !c.record_len(len) {
            st_abort(c);
        }
    }

    /// `synctex_record_node_glue` (`g`) and `_math` (`$`).
    fn st_record_point(&mut self, c: &mut Ctxt, kind: char, p: i32, size: i32) {
        let unit = c.unit;
        let (tag, line) = (self.st_tag(p, size), self.st_line(p, size));
        let len = if c.should_compress_v() {
            c.put(format!("{kind}{tag},{line}:{},=\n", c.curh / unit))
        } else {
            let l = c.put(format!(
                "{kind}{tag},{line}:{},{}\n",
                c.curh / unit,
                c.curv / unit
            ));
            c.lastv = c.curv;
            l
        };
        if !c.record_len(len) {
            st_abort(c);
        }
    }

    /// `synctex_record_node_kern`.
    fn st_record_kern(&mut self, c: &mut Ctxt, p: i32) {
        let unit = c.unit;
        let (tag, line) = (self.st_tag(p, Self::MEDIUM), self.st_line(p, Self::MEDIUM));
        let w = self.st_int(p + width_offset) / unit;
        let len = if c.should_compress_v() {
            c.put(format!("k{tag},{line}:{},=:{w}\n", c.curh / unit))
        } else {
            let l = c.put(format!(
                "k{tag},{line}:{},{}:{w}\n",
                c.curh / unit,
                c.curv / unit
            ));
            c.lastv = c.curv;
            l
        };
        if !c.record_len(len) {
            st_abort(c);
        }
    }

    /// `synctex_record_node_rule`.
    fn st_record_rule(&mut self, c: &mut Ctxt, p: i32) {
        let unit = c.unit;
        let (tag, line) = (self.st_tag(p, Self::RULE), self.st_line(p, Self::RULE));
        let (w, h, d) = (
            self.st_rule().0 / unit,
            self.st_rule().1 / unit,
            self.st_rule().2 / unit,
        );
        let len = if c.should_compress_v() {
            c.put(format!("r{tag},{line}:{},=:{w},{h},{d}\n", c.curh / unit))
        } else {
            let l = c.put(format!(
                "r{tag},{line}:{},{}:{w},{h},{d}\n",
                c.curh / unit,
                c.curv / unit
            ));
            c.lastv = c.curv;
            l
        };
        if !c.record_len(len) {
            st_abort(c);
        }
    }
}

/// pdfTeX (`synctex-pdftex.h`).
impl Engine for Globals {
    const XETEX: bool = false;
    const BOX: i32 = box_node_size;
    const RULE: i32 = rule_node_size;
    const MEDIUM: i32 = medium_node_size;
    fn st_int(&self, p: i32) -> i32 {
        self.mem[p as usize].int()
    }
    fn st_type(&self, p: i32) -> i32 {
        self.mem[p as usize].hh().b0()
    }
    fn st_tag(&self, p: i32, size: i32) -> i32 {
        self.st_int(p + size - 2)
    }
    fn st_line(&self, p: i32, size: i32) -> i32 {
        self.st_int(p + size - 1)
    }
    fn synctex_value(&self) -> i32 {
        self.eqtb[SYNCTEX_LOC - 1].int()
    }
    fn set_synctex_value(&mut self, v: i32) {
        self.eqtb[SYNCTEX_LOC - 1].set_int(v);
    }
    fn st_cur_h(&self) -> i32 {
        self.cur_h
    }
    fn st_cur_v(&self) -> i32 {
        self.cur_v
    }
    fn st_rule(&self) -> (i32, i32, i32) {
        (self.rule_wd, self.rule_ht, self.rule_dp)
    }
    fn st_total_pages(&self) -> i32 {
        self.total_pages
    }
    fn st_cur_form(&self) -> i32 {
        self.pdf_cur_form
    }
    fn st_interaction(&self) -> i32 {
        self.interaction
    }
    /// `pdfoutputvalue>0`.
    fn st_offset_is_pdf(&self) -> bool {
        self.pdf_output_value > 0
    }
    fn st_output_name(&self) -> &'static str {
        if self.pdf_output_value > 0 {
            "pdf"
        } else {
            "dvi"
        }
    }
    fn st_job_name(&self) -> String {
        if self.job_name == 0 {
            return String::new();
        }
        String::from_utf8_lossy(&self.str_bytes(self.job_name)).into_owned()
    }
    fn st_log_name(&self) -> String {
        String::from_utf8_lossy(&self.str_bytes(self.log_name)).into_owned()
    }
    fn st_full_name(&self) -> Option<String> {
        system::full_name_of_file()
    }
    fn st_cur_tag(&self) -> i32 {
        self.cur_input.synctex_node_tag_field
    }
    fn st_untag(&mut self) {
        // Off by a sheet with \synctex=0: changes/synctex.ch saw it, and
        // gave the file no number.
        if self.synctex_state == synctex_is_off {
            return;
        }
        // `synctex_tag` keeps its number: the line-shift journal's.
        let outer = self.input_stack[(self.input_ptr - 1) as usize].synctex_node_tag_field;
        self.cur_input.synctex_node_tag_field = outer;
        self.synctex_node_counter -= 1;
        self.synctex_state = synctex_is_off;
    }
    fn st_resident(&self) -> bool {
        system::is_resident()
    }
    fn st_printf(&mut self, s: &str) {
        system::term_raw(s.as_bytes());
    }
}

/// The routines changes/synctex.ch declares `external`.
impl Globals {
    pub fn synctex_reset(&mut self) {
        Engine::synctex_reset(self)
    }
    pub fn synctex_init_command(&mut self) {
        Engine::synctex_init_command(self)
    }
    pub fn synctex_start_input(&mut self) {
        Engine::synctex_start_input(self)
    }
    pub fn synctex_terminate(&mut self, log_opened: bool) {
        Engine::synctex_terminate(self, log_opened)
    }
    pub fn synctex_abort(&mut self, log_opened: bool) {
        Engine::synctex_abort(self, log_opened)
    }
    pub fn synctex_sheet(&mut self, mag: i32) {
        Engine::synctex_sheet(self, mag)
    }
    pub fn synctex_teehs(&mut self) {
        Engine::synctex_teehs(self)
    }
    pub fn synctex_pdfxform(&mut self, p: i32) {
        Engine::synctex_pdfxform(self, p)
    }
    pub fn synctex_mrofxfdp(&mut self) {
        Engine::synctex_mrofxfdp(self)
    }
    pub fn synctex_pdfrefxform(&mut self, objnum: i32) {
        Engine::synctex_pdfrefxform(self, objnum)
    }
    pub fn synctex_vlist(&mut self, b: i32) {
        Engine::synctex_vlist(self, b)
    }
    pub fn synctex_tsilv(&mut self, b: i32) {
        Engine::synctex_tsilv(self, b)
    }
    pub fn synctex_void_vlist(&mut self, p: i32, b: i32) {
        Engine::synctex_void_vlist(self, p, b)
    }
    pub fn synctex_hlist(&mut self, b: i32) {
        Engine::synctex_hlist(self, b)
    }
    pub fn synctex_tsilh(&mut self, b: i32) {
        Engine::synctex_tsilh(self, b)
    }
    pub fn synctex_void_hlist(&mut self, p: i32, b: i32) {
        Engine::synctex_void_hlist(self, p, b)
    }
    pub fn synctex_math(&mut self, p: i32, b: i32) {
        Engine::synctex_math(self, p, b)
    }
    pub fn synctex_horizontal_rule_or_glue(&mut self, p: i32, b: i32) {
        Engine::synctex_horizontal_rule_or_glue(self, p, b)
    }
    pub fn synctex_kern(&mut self, p: i32, b: i32) {
        Engine::synctex_kern(self, p, b)
    }
    pub fn synctex_current(&mut self) {
        Engine::synctex_current(self)
    }
}

/// A sheet or form in a resident host, which opens no file: the controller
/// is off, as `synctex_prepare_content`'s failure would leave it, without
/// reading the command line's option (which would set \synctex to 0 in the
/// middle of the run) and without the warning that `-synctex=0` disabled
/// it, which an off controller gives at the next sheet once the document
/// sets \synctex (its state is the host thread's and outlives the run).
fn st_resident_off() {
    with(|c| {
        c.off = true;
        c.warn = true;
    });
}

/// `synctexabort`.
fn st_abort(c: &mut Ctxt) {
    if let Some(f) = c.file.take() {
        f.close();
        if let Some(b) = c.busy_name.take() {
            let _ = std::fs::remove_file(b);
        }
    }
    c.root_name = None;
    c.off = true;
}

/// `synctex_record_preamble`.
fn st_record_preamble(c: &mut Ctxt) -> bool {
    let v = if c.options > SYNCTEX_VERSION {
        c.options
    } else {
        SYNCTEX_VERSION
    };
    let len = c.put(format!("SyncTeX Version:{v}\n"));
    if len > 0 {
        c.total_length = len;
        return true;
    }
    st_abort(c);
    false
}

/// `synctex_record_input`.
fn st_record_input(c: &mut Ctxt, tag: i32, name: &str) -> bool {
    // (a name that is not UTF-8 as its bytes, as pdfTeX writes it:
    // `os::name_bytes`)
    let mut line = format!("Input:{tag}:").into_bytes();
    line.extend_from_slice(&crate::os::name_bytes(name));
    line.push(b'\n');
    let len = c.put_bytes(&line);
    if len > 0 {
        c.total_length += len;
        return true;
    }
    st_abort(c);
    false
}

/// `synctex_record_anchor`.
fn st_record_anchor(c: &mut Ctxt) -> bool {
    let len = c.put(format!("!{}\n", c.total_length));
    if len > 0 {
        c.total_length = len;
        c.count += 1;
        return true;
    }
    st_abort(c);
    false
}

/// `synctex_record_content`.
fn st_record_content(c: &mut Ctxt) -> bool {
    let len = c.put("Content:\n".into());
    if len > 0 {
        c.total_length += len;
        return true;
    }
    st_abort(c);
    false
}

/// `synctex_record_sheet`.
fn st_record_sheet(c: &mut Ctxt, sheet: i32) -> bool {
    if st_record_anchor(c) {
        let len = c.put(format!("{{{sheet}\n"));
        if c.record_len(len) {
            return true;
        }
    }
    st_abort(c);
    false
}

/// `synctex_record_teehs`.
fn st_record_teehs(c: &mut Ctxt, sheet: i32) -> bool {
    if st_record_anchor(c) {
        let len = c.put(format!("}}{sheet}\n"));
        if c.record_len(len) {
            return true;
        }
    }
    st_abort(c);
    false
}

/// `synctex_record_count`.
fn st_record_count(c: &mut Ctxt) -> bool {
    let len = c.put(format!("Count:{}\n", c.count));
    if len > 0 {
        c.total_length += len;
        return true;
    }
    st_abort(c);
    false
}

/// `synctex_record_postamble`.
fn st_record_postamble(c: &mut Ctxt) -> bool {
    if st_record_anchor(c) {
        let len = c.put("Postamble:\n".into());
        if len > 0 {
            c.total_length += len;
            if st_record_count(c) && st_record_anchor(c) {
                let len = c.put("Post scriptum:\n".into());
                if len > 0 {
                    c.total_length += len;
                    return true;
                }
            }
        }
    }
    st_abort(c);
    false
}
