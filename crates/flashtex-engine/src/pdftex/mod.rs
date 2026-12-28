//! pdfTeX's C parts, behind the interface `changes/ext.ch` declares.
//!
//! In TeX Live, pdftex.web calls routines written in C (`pdftexdir/*.c`,
//! declared to web2c by `pdftex.defines`). `changes/ext.ch` declares them as
//! Pascal `external` routines, so the translated engine calls them with their
//! real types, and their bodies are here, one module per C file:
//!
//! | module | C original | state |
//! |---|---|---|
//! | [`utils`] | `utils.c`, `texmfmp.c` | ported: arithmetic, dates, escapes, file queries, MD5, colour stacks, `\pdfsave`/`\pdfsetmatrix`; `\pdfmatch` is not |
//! | [`vfpacket`] | `vfpacket.c` | ported |
//! | [`avlstuff`] | `avlstuff.c` | ported (a map per object type) |
//! | [`output`] | `pdftex.h`'s `writepdf`, `writezip.c`, `utils.c`'s output routines | ported; streams compressed by TeX Live's zlib ([`zlib`]) |
//! | [`mapfile`] | `mapfile.c` | ported |
//! | [`subfont`] | `subfont.c` | ported: subfont map entries (`name@sfd@`) |
//! | [`writefont`] | `writefont.c` | ported |
//! | [`writet1`] | `writet1.c` | rewritten into idiomatic Rust (docs/design/engine-v2/REWRITE.md §6): Type 1 embedding and subsetting |
//! | [`writeenc`] | `writeenc.c` | ported |
//! | [`tounicode`] | `tounicode.c` | ported |
//! | [`writet3`] | `writet3.c`, `pkin.c` | ported: PK bitmap fonts (found or made by kpathsea's linked `kpse_find_pk`, which runs mktexpk) and `.pgc` files as Type 3 |
//! | [`writettf`] | `writettf.c` | ported: TrueType embedding and subsetting, OpenType (CFF) embedding |
//! | [`macnames`] | `macnames.c` | ported (tables) |
//! | [`images`] | `writeimg.c` | ported: the image table, type detection, dispatch, (un)dumping |
//! | [`writepng`] | `writepng.c` | ported, over TeX Live's libpng (linked, `csrc/png_shim.c`); IDAT copied unchanged where pdfTeX copies it |
//! | [`writejpg`] | `writejpg.c` | ported |
//! | [`writejbig2`] | `writejbig2.c` | ported |
//! | [`pdftoepdf`] | `pdftoepdf.cc` | ported, over TeX Live's xpdf (linked, [`xpdf`], `csrc/xpdf_shim.cc`) |
//! | [`epdf`] | `epdf.c` | ported |
//!
//! The font backend's globals are one struct, [`fonts::Fonts`]; see there.
//! [`cfmt`] calls the C library's own `sprintf`/`sscanf` where pdfTeX's C
//! code formats or parses floating-point numbers.
//!
//! The C files keep their state in C globals; here it is in [`CState`], one
//! per thread (one engine runs per thread).

pub mod avlstuff;
pub mod cfile;
pub mod cfmt;
pub mod destsort;
pub mod epdf;
pub mod fmtable;
pub mod fonts;
pub mod images;
pub mod macnames;
pub mod mapfile;
pub mod md5;
pub mod output;
pub mod pdftoepdf;
pub mod shared;
pub mod subfont;
pub mod tounicode;
pub mod utils;
pub mod vfpacket;
pub mod writeenc;
pub mod writefont;
pub mod writejbig2;
pub mod writejpg;
pub mod writepng;
pub mod writet1;
pub mod writet3;
pub mod writettf;
pub mod xpdf;
/// TeX Live's zlib, built and bound by the runtime (crates/flashtex-runtime,
/// docs/design/xetex/PLAN.md §3.3), under its old path.
pub use flashtex_runtime::zlib;

use crate::generated::Globals;
use std::cell::RefCell;

/// The C globals of pdfTeX's C parts.
///
/// A checkpoint clones this after every page (DESIGN.md §5.2), so what is
/// large and changes rarely is [`shared::Shared`] (copied on its first
/// write after a checkpoint) and what grows a little per page is sharded
/// ([`shared::ShardMap`], in `avl`); the rest is small.
#[derive(Default, Clone)]
pub struct CState {
    pub utils: utils::State,
    pub vf: shared::Shared<vfpacket::State>,
    pub avl: avlstuff::State,
    pub fonts: fonts::Fonts,
    /// The font backend is out (see [`Globals::with_fonts`]).
    pub fonts_busy: bool,
    /// Not shared: it holds the zlib stream, which a copy does not carry.
    pub out: output::State,
    /// The image table and the image writers' state.
    pub img: shared::Shared<images::State>,
}

thread_local! {
    static STATE: RefCell<CState> = RefCell::new(CState::default());
}

/// Run `f` with the C state of this thread.
pub fn with_state<R>(f: impl FnOnce(&mut CState) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

thread_local! {
    static WARNINGS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static PREVIEW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static LAST_BYTE_READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static MATRIX_USES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static GARBAGE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static UNSET_READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static GARBAGE_READ: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether this run's memory may hold, in words pdfTeX leaves unset, values
/// a run from scratch would not (lane REVIEW): a comparison that let the
/// variable-size memory differ (dead words, free cells, nodes at other
/// addresses, a destination's unset words: `crate::incr`) kept the old
/// run's, or a BOX-MEMO replay left out its call's scratch nodes. Of such
/// words pdfTeX reads only a destination's, under a `\pdfsetmatrix`
/// (`note_unset_read`). Part of every checkpoint's host record.
pub fn garbage() -> bool {
    GARBAGE.with(|c| c.get())
}

pub fn set_garbage(on: bool) {
    GARBAGE.with(|c| c.set(on));
}

/// How many times this run has read a destination's unset words (a
/// `\pdfdest` other than `fitr` shipped under a `\pdfsetmatrix`:
/// `do_dest`'s `set_rect_dimens`). Part of every checkpoint's host record:
/// the comparisons' evidence that the old run's pages they keep read none.
pub fn unset_reads() -> u64 {
    UNSET_READS.with(|c| c.get())
}

pub fn set_unset_reads(n: u64) {
    UNSET_READS.with(|c| c.set(n));
}

/// `do_dest` reads a destination's unset words: counted, and when the
/// memory may differ from a scratch run's there (`garbage`), what it read
/// may too: the compile is redone from scratch (`take_garbage_read`).
pub fn note_unset_read() {
    UNSET_READS.with(|c| c.set(c.get() + 1));
    if garbage() {
        GARBAGE_READ.with(|c| c.set(true));
    }
    crate::capacity::note_unset();
}

/// Whether a read `note_unset_read` flagged is pending (`take_garbage_read`
/// has not taken it).
pub fn garbage_read_pending() -> bool {
    GARBAGE_READ.with(|c| c.get())
}

/// Whether a read `note_unset_read` flagged happened since the last call.
pub fn take_garbage_read() -> bool {
    GARBAGE_READ.with(|c| c.replace(false))
}

/// How many times this run has found a `\pdfsetmatrix` in effect
/// (`matrixused` true): the convergence test's evidence that an old run's
/// future never read the dimensions of a destination that `\pdfdest`
/// leaves unset (`crate::iso`). Part of every checkpoint's host record.
pub fn matrix_uses() -> u64 {
    MATRIX_USES.with(|c| c.get())
}

pub fn set_matrix_uses(n: u64) {
    MATRIX_USES.with(|c| c.set(n));
}

/// How many times this run has read `pdf_last_byte` (`pdf_newline`): the
/// convergence test's evidence that an old run's future never read it
/// (`crate::incr`). Part of every checkpoint's host record.
pub fn last_byte_reads() -> u64 {
    LAST_BYTE_READS.with(|c| c.get())
}

pub fn set_last_byte_reads(n: u64) {
    LAST_BYTE_READS.with(|c| c.set(n));
}

/// Preview mode (`crate::incr`): PDF streams are stored (zlib level 0), not
/// compressed. Nothing the engine prints or computes depends on the level
/// zlib is given, only the PDF's bytes; the export is a separate normal run.
/// And a line whose glue setting pdfTeX leaves unset is neither stretched
/// nor shrunk (`flashtex_glue_unset`).
pub fn set_preview(on: bool) {
    PREVIEW.with(|p| p.set(on));
}

pub fn preview() -> bool {
    PREVIEW.with(|p| p.get())
}

impl crate::generated::Globals {
    /// `hpack` returns the line `r` without its glue setting
    /// (changes/unsetglue.ch): it holds what its words held before, which is
    /// what a run from scratch has there only while the nodes lie as in one:
    /// not after a BOX-MEMO replay or a jump to an old run. So the preview
    /// neither stretches nor shrinks it; any other run, an export for one,
    /// leaves it as pdfTeX does, and starts over if it has replayed a call.
    pub fn flashtex_glue_unset(&mut self, r: i32) {
        if preview() {
            let r = r as usize;
            self.mem[r + 5].set_hh_b0(0);
            self.mem[r + 5].set_hh_b1(0);
            self.mem[r + 6].set_gr(0.0);
        } else {
            crate::capacity::note_unset();
        }
    }
}

/// How many `pdftex_warn`s this thread has printed (to tell whether a
/// cached computation printed anything, `mapfile::MapCache`), with other
/// printing a cache could not replay ([`note_printed`]).
pub fn warnings_so_far() -> u64 {
    WARNINGS.with(|w| w.get())
}

/// `check_buf`'s message (ptexmac.h) for a use at `line` of pdftexdir's
/// `file`; see [`Globals::check_buf_fail`].
pub(crate) fn check_buf_msg(file: &str, line: u32) -> String {
    format!("buffer overflow at file ../../../texk/web2c/pdftexdir/{file}, line {line}")
}

/// Count something printed that a cached map parse would not print again
/// (subfont.rs's `{...sfd}`), as a warning counts.
pub fn note_printed() {
    WARNINGS.with(|w| w.set(w.get() + 1));
}

/// Forget all C state (a new job in the same thread).
pub fn reset_state() {
    STATE.with(|s| *s.borrow_mut() = CState::default());
    crate::displaylist::engine_reset();
    crate::lineshift::reset();
    crate::incr::reset_full_walks();
}

crate::codec_struct!(CState {
    utils,
    vf,
    avl,
    fonts,
    fonts_busy,
    out,
    img
});

fn enc_of<T: crate::persist::Codec>(x: &T) -> Vec<u8> {
    let mut w = vec![];
    x.enc(&mut w);
    w
}

fn same_enc<T: crate::persist::Codec>(a: &T, b: &T) -> bool {
    enc_of(a) == enc_of(b)
}

fn same_shared<T: Clone + crate::persist::Codec>(
    a: &shared::Shared<T>,
    b: &shared::Shared<T>,
) -> bool {
    shared::Shared::ptr_eq(a, b) || same_enc(&**a, &**b)
}

impl CState {
    /// Whether two C states are the same (the convergence test, DESIGN.md
    /// §5.3). Shared parts that are the same copy are equal without a look;
    /// the rest is compared by its persisted encoding (which lists every
    /// field; maps in key order), the named-object maps by content, the
    /// image table by what each image is. A `false` only costs a missed
    /// convergence, so a part with no exact comparison compares unequal.
    /// `same_as` but for the `avl` maps (OBJ-RENUMBER: their differences
    /// are `avl.differences`).
    pub fn same_but_avl(&self, o: &CState) -> bool {
        let mut a = self.clone();
        a.avl = o.avl.clone();
        a.same_as(o)
    }

    pub fn same_as(&self, o: &CState) -> bool {
        self.first_difference(o).is_none()
    }

    /// The first part `same_as` finds different (`None`: the same).
    pub fn first_difference(&self, o: &CState) -> Option<&'static str> {
        let (f, g) = (&self.fonts, &o.fonts);
        let parts: [(&'static str, &dyn Fn() -> bool); 10] = [
            ("utils", &|| same_enc(&self.utils, &o.utils)),
            ("vf", &|| {
                shared::Shared::ptr_eq(&self.vf, &o.vf) || self.vf.same_as(&o.vf)
            }),
            ("avl", &|| self.avl.same_as(&o.avl)),
            ("fonts_busy", &|| self.fonts_busy == o.fonts_busy),
            ("out", &|| same_enc(&self.out, &o.out)),
            ("map", &|| f.map.same_as(&g.map)),
            ("enc", &|| same_shared(&f.enc, &g.enc)),
            ("wf", &|| same_shared(&f.wf, &g.wf)),
            ("tu", &|| same_shared(&f.tu, &g.tu)),
            ("img", &|| {
                shared::Shared::ptr_eq(&self.img, &o.img) || self.img.same_as(&o.img)
            }),
        ];
        parts.iter().find(|(_, same)| !same()).map(|(n, _)| *n)
    }

    /// `first_difference` with the AVL maps' first differing entry.
    pub fn difference_detail(&self, o: &CState) -> Option<String> {
        let part = self.first_difference(o)?;
        Some(match part {
            "avl" => format!(
                "avl: {}",
                self.avl.first_difference(&o.avl).unwrap_or_default()
            ),
            p => p.to_string(),
        })
    }
}

/// A copy of this thread's C state, for a checkpoint (`crate::checkpoint`).
/// Checkpoints are taken between commands, when the font backend is never
/// out (`with_fonts` runs inside one primitive). `Err` when a part holds
/// state a checkpoint cannot copy.
pub fn snapshot_state() -> Result<CState, String> {
    with_state(|s| {
        assert!(!s.fonts_busy, "checkpoint while the font backend is out");
        Ok(s.clone())
    })
}

/// Replace this thread's C state (restoring a checkpoint).
pub fn restore_state(st: CState) {
    crate::displaylist::restored();
    STATE.with(|s| *s.borrow_mut() = st);
}

impl Globals {
    /// The bytes of string `s` of the string pool.
    pub fn str_bytes(&self, s: i32) -> Vec<u8> {
        let (a, b) = (
            self.str_start[s as usize] as usize,
            self.str_start[s as usize + 1] as usize,
        );
        self.str_pool[a..b].iter().map(|&c| c as u8).collect()
    }

    /// The bytes of the string being built, from `start` to `pool_ptr`.
    pub fn pool_bytes_from(&self, start: i32) -> Vec<u8> {
        self.str_pool[start as usize..self.pool_ptr as usize]
            .iter()
            .map(|&c| c as u8)
            .collect()
    }

    /// Append bytes at `pool_ptr`, as the C parts do (`strpool[poolptr++]`).
    /// Like them, an overflowing append stops at `pool_size` and leaves the
    /// error to the next `str_room`.
    pub fn pool_append(&mut self, bytes: &[u8]) {
        let size = crate::generated::consts::pool_size;
        for &b in bytes {
            if self.pool_ptr >= size {
                self.pool_ptr = size;
                return;
            }
            self.str_pool[self.pool_ptr as usize] = b as i32;
            self.pool_ptr += 1;
        }
    }

    /// `maketexstring` (pdftexdir/utils.c): a new pool string with these
    /// bytes, or `""` (`getnullstr`) for none. Unlike the appends above, it
    /// does not leave a string that does not fit to the next `str_room`: its
    /// `check_buf(poolptr + l, poolsize)` stops the run with `pdftex_fail`
    /// (utils.c line 183 in TeX Live 2026, which the message names). Every
    /// string web2c's C parts make goes through it: the full name of each
    /// `\input` file, `-jobname`, the banner, the C parts' file names.
    pub fn make_tex_string(&mut self, bytes: &[u8]) -> i32 {
        if bytes.is_empty() {
            return self.null_str();
        }
        if self.pool_ptr as usize + bytes.len() > crate::generated::consts::pool_size as usize {
            self.check_buf_fail("utils.c", 183);
        }
        for &b in bytes {
            self.str_pool[self.pool_ptr as usize] = b as i32;
            self.pool_ptr += 1;
        }
        self.make_string()
    }

    /// ptexmac.h's `set_cur_file_name(s)`: `cur_file_name = s`, then
    /// `packfilename(maketexstring(s), getnullstr(), getnullstr())`. The
    /// string `maketexstring` makes is never flushed, so it stays in the pool
    /// (`\tracingstats` counts it). Nothing here opens files through
    /// `name_of_file` afterwards, so it is not packed.
    pub fn set_cur_file_name_str(&mut self, s: Option<&[u8]>) {
        output::set_cur_file_name(s);
        if let Some(s) = s.filter(|s| !s.is_empty()) {
            self.make_tex_string(s);
        }
    }

    /// `check_buf`'s failure (ptexmac.h): `pdftex_fail("buffer overflow at
    /// file %s, line %d", __FILE__, __LINE__)`, with `__FILE__` as TeX
    /// Live's build compiles pdftexdir's files and `__LINE__` the line of
    /// the outermost macro use (`read_field`, `append_eol`, ...) in `file`.
    pub(crate) fn check_buf_fail(&mut self, file: &str, line: u32) -> ! {
        self.pdftex_fail(&check_buf_msg(file, line))
    }

    /// `pdftex_warn` (utils.c): the same layout as pdftex.web's
    /// `pdf_warning`.
    pub fn pdftex_warn(&mut self, msg: &str) {
        self.pdftex_warn_bytes(msg.as_bytes())
    }

    /// `pdftex_warn` of a message that need not be UTF-8 (glyph and file
    /// names are bytes).
    pub fn pdftex_warn_bytes(&mut self, msg: &[u8]) {
        WARNINGS.with(|w| w.set(w.get() + 1));
        self.print_ln();
        self.print_ln();
        self.print_bytes(b"pdfTeX warning: ");
        let name = crate::system::invocation_name();
        self.print_bytes(name.as_bytes());
        if let Some(f) = output::cur_file_name() {
            self.print_bytes(b" (file ");
            self.print_bytes(&f);
            self.print_bytes(b")");
        }
        self.print_bytes(b": ");
        self.print_bytes(output::printf_cut(msg));
        self.print_ln();
    }

    /// Print raw bytes, as `tex_printf` does through a temporary string
    /// (`print` of a string prints its characters with `print_char`).
    pub fn print_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.print_char(b as i32);
        }
    }
}
