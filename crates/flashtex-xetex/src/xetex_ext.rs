//! XeTeX's C parts behind the interface of `changes/ext.ch`:
//! `XeTeX_ext.c`, `XeTeX_pic.c`, `XeTeXOTMath.cpp`, `hz.cpp`, `trans.c`,
//! `xetex.h`'s macros, and the texmfmp.c routines xetex.web calls. XeTeX's
//! own code is MIT-licensed (third_party/xetex/COPYING); the ports here keep
//! its behaviour, and its notices are in `LICENSE` of this crate.
//!
//! Native fonts (phase S1) and OpenType math (S2) are in `crate::native`,
//! pictures (S2) in `crate::pic`, Graphite's feature queries in
//! `crate::native::graphite`, the AAT routines (macOS only) in
//! `crate::native::aat`.

use crate::generated::types::{real_point, transform};
use crate::generated::Globals;
use crate::state::Object;
use crate::teckit;
use std::sync::{Arc, Mutex};

/// A TECkit converter (XeTeX_ext.c's `TECkit_Converter`), the object of a
/// font mapping's handle in `Host::handles`. XeTeX never frees one; it is
/// disposed of when the last engine state (or checkpoint) holding it goes.
/// Every conversion resets it, so between calls it holds no state and
/// checkpoints can share it. The mutex makes it Send + Sync (an engine may
/// move between threads, `Globals` is `Send`); a mapping is used by one
/// engine at a time, so it is never contended.
pub struct Mapping(Mutex<Converter>, pub Option<(String, bool)>);

/// TECkit's converter pointer. TECkit keeps no thread-local or global state
/// per converter, so it may be used from any one thread at a time.
pub struct Converter(teckit::TECkit_Converter);

// SAFETY: see `Converter`; `Mapping`'s mutex serialises every use.
unsafe impl Send for Converter {}

impl Mapping {
    /// `TECkit_CreateConverter` over a compiled mapping (`.tec` bytes, which
    /// TECkit copies): a byte mapping (Unicode to bytes, the mapping's
    /// reverse direction) for a TFM font, else UTF-16 to UTF-16 forward,
    /// as XeTeX_ext.c's `load_mapping_file` makes them. None if TECkit
    /// cannot use the file.
    pub fn new(mut tec: Vec<u8>, byte_mapping: bool) -> Option<Mapping> {
        let mut cnv: teckit::TECkit_Converter = std::ptr::null_mut();
        let (forward, target) = if byte_mapping {
            (0, teckit::kForm_Bytes)
        } else {
            (1, teckit::UTF16_NATIVE)
        };
        // SAFETY: `tec` is valid for its length for the call.
        unsafe {
            teckit::TECkit_CreateConverter(
                tec.as_mut_ptr(),
                tec.len() as u32,
                forward,
                teckit::UTF16_NATIVE,
                target,
                &mut cnv,
            );
        }
        (!cnv.is_null()).then(|| Mapping(Mutex::new(Converter(cnv)), None))
    }

    /// XeTeX_ext.c's normalizer for `apply_normalization`: no mapping,
    /// native UTF-32 to native UTF-32 in NFC (`nfd` false) or NFD. Err is
    /// TECkit's status if it cannot be made.
    pub fn normalizer(nfd: bool) -> Result<Mapping, teckit::TECkit_Status> {
        let mut cnv: teckit::TECkit_Converter = std::ptr::null_mut();
        let form = if nfd {
            teckit::kForm_NFD
        } else {
            teckit::kForm_NFC
        };
        // SAFETY: TECkit accepts no mapping (null, 0) for a normalizer.
        let status = unsafe {
            teckit::TECkit_CreateConverter(
                std::ptr::null_mut(),
                0,
                1,
                teckit::NATIVE_UTF32,
                teckit::NATIVE_UTF32 | form,
                &mut cnv,
            )
        };
        if status != teckit::kStatus_NoError || cnv.is_null() {
            return Err(status);
        }
        Ok(Mapping(Mutex::new(Converter(cnv)), None))
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: a converter TECkit made, disposed of once.
        unsafe {
            teckit::TECkit_DisposeConverter(self.0.get_mut().unwrap_or_else(|e| e.into_inner()).0);
        }
    }
}

impl Globals {
    // ---- xetex.h: the bit fields of a math code ---------------------------

    pub fn math_fam_field(&mut self, x: i32) -> i32 {
        ((x as u32 >> 24) & 0xFF) as i32
    }
    pub fn math_class_field(&mut self, x: i32) -> i32 {
        ((x as u32 >> 21) & 0x07) as i32
    }
    pub fn math_char_field(&mut self, x: i32) -> i32 {
        (x as u32 & 0x1FFFFF) as i32
    }
    pub fn set_family_field(&mut self, x: i32) -> i32 {
        ((x as u32 & 0xFF) << 24) as i32
    }
    pub fn set_class_field(&mut self, x: i32) -> i32 {
        ((x as u32 & 0x07) << 21) as i32
    }
    pub fn cast_to_ushort(&mut self, x: i32) -> i32 {
        (x as u32 & 0xFFFF) as i32
    }

    // ---- hz.cpp -----------------------------------------------------------

    pub fn get_cp_code(&mut self, f: i32, c: i32, side: i32) -> i32 {
        self.host
            .protrusion
            .get(&(f, c as u32, side))
            .copied()
            .unwrap_or(0)
    }
    pub fn set_cp_code(&mut self, f: i32, c: i32, side: i32, v: i32) {
        self.host.protrusion.insert((f, c as u32, side), v);
    }

    // ---- XeTeX_ext.c: native fonts (S0: none is ever found) ---------------

    pub fn xdv_buffer_byte(&mut self, k: i32) -> i32 {
        self.xdv_buffer[k as usize]
    }

    /// The UTF-16 code units of a native word node follow its
    /// `native_node_size` words, four to a word, low half first (C's
    /// `(uint16_t*)&mem[p+native_node_size]` on a little-endian machine).
    pub fn get_native_char(&mut self, p: i32, i: i32) -> i32 {
        let w = self.mem[(p + crate::generated::consts::native_node_size + i / 4) as usize];
        ((w.to_bits() >> (16 * (i % 4))) & 0xFFFF) as i32
    }
    pub fn set_native_char(&mut self, p: i32, i: i32, c: i32) {
        let k = (p + crate::generated::consts::native_node_size + i / 4) as usize;
        let sh = 16 * (i % 4);
        let w = self.mem[k].to_bits();
        let w = (w & !(0xFFFFu64 << sh)) | (((c as u64) & 0xFFFF) << sh);
        self.mem[k] = crate::generated::types::memory_word::from_bits(w);
    }
    /// `get_native_usv`: the character at `i`, a surrogate pair read as one.
    pub fn get_native_usv(&mut self, p: i32, i: i32) -> i32 {
        let c = self.get_native_char(p, i);
        if (0xD800..0xDC00).contains(&c) {
            let lo = self.get_native_char(p, i + 1);
            0x10000 + (c - 0xD800) * 0x400 + lo - 0xDC00
        } else {
            c
        }
    }

    // ---- AAT (XeTeX_ext.c over crate::native::aat; macOS only) -------------

    /// `aatfontget`. Off macOS no AAT font is made, so these are never
    /// reached there.
    pub fn aat_font_get(&mut self, _what: i32, _engine: i32) -> i32 {
        #[cfg(target_os = "macos")]
        if let Some(e) = self.aat_engine(_engine) {
            return e.get(_what);
        }
        -1
    }
    /// `aatfontget1`.
    pub fn aat_font_get_1(&mut self, _what: i32, _engine: i32, _p: i32) -> i32 {
        #[cfg(target_os = "macos")]
        if let Some(e) = self.aat_engine(_engine) {
            return e.get_1(_what, _p);
        }
        -1
    }
    /// `aatfontget2`.
    pub fn aat_font_get_2(&mut self, _what: i32, _engine: i32, _p1: i32, _p2: i32) -> i32 {
        #[cfg(target_os = "macos")]
        if let Some(e) = self.aat_engine(_engine) {
            return e.get_2(_what, _p1, _p2);
        }
        -1
    }
    /// `aatfontgetnamed`: the name is the packed name.
    pub fn aat_font_get_named(&mut self, _what: i32, _engine: i32) -> i32 {
        #[cfg(target_os = "macos")]
        if let Some(e) = self.aat_engine(_engine) {
            return e.get_named(_what, &self.packed_name());
        }
        -1
    }
    /// `aatfontgetnamed1`.
    pub fn aat_font_get_named_1(&mut self, _what: i32, _engine: i32, _p: i32) -> i32 {
        #[cfg(target_os = "macos")]
        if let Some(e) = self.aat_engine(_engine) {
            return e.get_named_1(_what, _p, &self.packed_name());
        }
        -1
    }
    /// `aatprintfontname`: `printchars`, one UTF-16 unit at a time.
    pub fn aat_print_font_name(&mut self, _what: i32, _engine: i32, _p1: i32, _p2: i32) {
        #[cfg(target_os = "macos")]
        if let Some(e) = self.aat_engine(_engine) {
            for u in e.print_name(_what, _p1, _p2) {
                self.print_char(u as i32);
            }
        }
    }

    // ---- Graphite (XeTeX_ext.c over crate::native::graphite) --------------

    /// The packed name (`nameoffile + 1`, `namelength` bytes).
    fn packed_name(&self) -> Vec<u8> {
        let n = (self.name_length.max(0) as usize).min(self.name_of_file.len());
        self.name_of_file[..n].to_vec()
    }

    /// `grfontgetnamed`: `\XeTeXfindfeaturebyname`'s answer, the id of the
    /// feature whose label starts with the packed name, or -1.
    pub fn gr_font_get_named(&mut self, what: i32, engine: i32) -> i32 {
        const XETEX_FIND_FEATURE_BY_NAME: i32 = 10;
        let Some(e) = self.layout_engine(engine) else {
            return -1;
        };
        if what != XETEX_FIND_FEATURE_BY_NAME {
            return -1;
        }
        let name = self.packed_name();
        crate::native::graphite::find_feature_named(
            crate::native::graphite::Face::of(&e.font),
            &name,
        ) as i32
    }

    /// `grfontgetnamed1`: `\XeTeXfindselectorbyname`'s answer.
    pub fn gr_font_get_named_1(&mut self, what: i32, engine: i32, p: i32) -> i32 {
        const XETEX_FIND_SELECTOR_BY_NAME: i32 = 14;
        let Some(e) = self.layout_engine(engine) else {
            return -1;
        };
        if what != XETEX_FIND_SELECTOR_BY_NAME {
            return -1;
        }
        let name = self.packed_name();
        crate::native::graphite::find_feature_setting_named(
            crate::native::graphite::Face::of(&e.font),
            p as u32,
            &name,
        ) as i32
    }

    /// `grprintfontname`: a feature's or a setting's label. XeTeX_ext.h's
    /// codes are 8 and 9 (`XeTeX_feature_name`, `XeTeX_selector_name`),
    /// while xetex.web passes its own command codes
    /// (`XeTeX_feature_name_code` = 35, `XeTeX_selector_name_code` = 36), so
    /// in TeX Live 2026 `\XeTeXfeaturename` and `\XeTeXselectorname` print
    /// nothing; the comparison is kept.
    pub fn gr_print_font_name(&mut self, what: i32, engine: i32, p1: i32, p2: i32) {
        const XETEX_FEATURE_NAME: i32 = 8;
        const XETEX_SELECTOR_NAME: i32 = 9;
        let Some(e) = self.layout_engine(engine) else {
            return;
        };
        let face = crate::native::graphite::Face::of(&e.font);
        let name = match what {
            XETEX_FEATURE_NAME => crate::native::graphite::feature_label(face, p1 as u32),
            XETEX_SELECTOR_NAME => {
                crate::native::graphite::feature_setting_label(face, p1 as u32, p2 as u32)
            }
            _ => None,
        };
        if let Some(name) = name {
            self.print_bytes(&name);
        }
    }
    /// XeTeX_ext.c's `linebreakstart`: ICU's line break iterator for the
    /// locale of pool string `locale` (`\XeTeXlinebreaklocale`), given
    /// `native_text[s..s+len]` (`crate::native::linebreak`). Reached only
    /// with a native font. The Graphite branch (locale `G` and a Graphite
    /// font) returns at once in TeX Live only when `initGraphiteBreaking`
    /// succeeds, and it never does there: it needs
    /// `hb_graphite2_font_get_gr_font`, which HarfBuzz 12.3.2 always
    /// answers with NULL. So locale `G` goes to ICU like any other.
    ///
    /// As in the C, the iterator is kept between calls and opened again only
    /// when the locale's string number differs from the one it was opened
    /// for (`brkLocaleStrNum`), so the string's text is read once per
    /// number.
    pub fn linebreak_start(&mut self, _f: i32, locale: i32, s: i32, len: i32) {
        if locale != self.host.brk_locale_str_num || self.host.brk_iter.is_none() {
            let name = crate::system::tex_string_utf8(self, locale);
            self.host.brk_iter = Some(crate::native::linebreak::rules_for_locale(&name));
            self.host.brk_locale_str_num = locale;
        }
        let rules = self.host.brk_iter.expect("opened above");
        let text: Vec<u16> = (0..len.max(0))
            .map(|i| self.native_text[crate::ix::U((s + i) as usize)] as u16)
            .collect();
        self.host.brk_boundaries = crate::native::linebreak::boundaries(rules, &text);
        self.host.brk_next = 0;
    }

    /// XeTeX_ext.c's `linebreaknext`: `ubrk_next`, the next boundary of the
    /// text `linebreak_start` set, or `UBRK_DONE` (-1) after the last.
    pub fn linebreak_next(&mut self) -> i32 {
        match self.host.brk_boundaries.get(self.host.brk_next) {
            Some(&b) => {
                self.host.brk_next += 1;
                b
            }
            None => -1,
        }
    }

    // ---- TECkit mappings (XeTeX_ext.c) -------------------------------------

    /// `checkfortfmfontmapping`: a `:mapping=NAME` after a TFM font's name
    /// is cut off `name_of_file`, and NAME (from its first character above
    /// a space) is kept for `load_tfm_font_mapping`, which loads it once
    /// the TFM file has been read. C's `saved_mapping_name` is
    /// `Host::saved_mapping_name`.
    pub fn check_for_tfm_font_mapping(&mut self) {
        self.host.saved_mapping_name = None;
        // C's strstr((char*)nameoffile + 1, ":mapping="): the name
        // (`name_of_file[0..name_length]` here) ends at a NUL.
        let n = (self.name_length.max(0) as usize).min(self.name_of_file.len());
        let name = &self.name_of_file[..n];
        let name = &name[..name.iter().position(|&b| b == 0).unwrap_or(n)];
        let pat = b":mapping=";
        if let Some(i) = name.windows(pat.len()).position(|w| w == pat) {
            let rest = &name[i + pat.len()..];
            // `while (*cp && *cp <= ' ') ++cp;` with C's signed `char`
            // (TeX Live's macOS and x86 builds): bytes from 0x80 are skipped
            // too.
            let start = rest
                .iter()
                .position(|&b| b as i8 > b' ' as i8)
                .unwrap_or(rest.len());
            if start < rest.len() {
                self.host.saved_mapping_name = Some(rest[start..].to_vec());
            }
            self.name_of_file[i] = 0;
            self.name_length = i as i32;
        }
    }

    /// `loadtfmfontmapping`: the mapping `check_for_tfm_font_mapping` kept,
    /// loaded as a byte mapping (a handle, 0 if none); it is then
    /// forgotten.
    pub fn load_tfm_font_mapping(&mut self) -> i32 {
        match self.host.saved_mapping_name.take() {
            Some(name) => self.load_mapping_file(&name, true),
            None => 0,
        }
    }

    /// `applytfmfontmapping`: character `c` of a TFM font through its byte
    /// mapping (Unicode to bytes): the first byte out, or 0 if none.
    pub fn apply_tfm_font_mapping(&mut self, m: i32, c: i32) -> i32 {
        let Some(map) = self.mapping(m) else {
            return 0;
        };
        // C: `UniChar in = c`.
        let input = (c as u16).to_ne_bytes();
        let mut out = [0u8; 2];
        let (mut in_used, mut out_used) = (0u32, 0u32);
        let conv = map.0.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: a live converter; the buffers are as long as said.
        unsafe {
            teckit::TECkit_ConvertBuffer(
                conv.0,
                input.as_ptr(),
                input.len() as u32,
                &mut in_used,
                out.as_mut_ptr(),
                out.len() as u32,
                &mut out_used,
                1,
            );
            teckit::TECkit_ResetConverter(conv.0);
        }
        if out_used < 1 {
            0
        } else {
            i32::from(out[0])
        }
    }

    /// xetex.web's `apply_mapping(font_mapping[f],
    /// addressof(str_pool[s]), len)`: `str_pool[s..s+len]` through the
    /// mapping into `mapped_text`; the number of UTF-16 units there.
    pub fn apply_mapping_pool(&mut self, m: i32, s: i32, len: i32) -> i32 {
        let (s, len) = (s.max(0) as usize, len.max(0) as usize);
        let text: Vec<u16> = self.str_pool[s..s + len]
            .iter()
            .map(|&u| u as u16)
            .collect();
        self.apply_mapping(m, &text)
    }

    /// xetex.web's `apply_mapping(font_mapping[f], native_text, len)`:
    /// `native_text[0..len]` through the mapping into `mapped_text`.
    pub fn apply_mapping_native(&mut self, m: i32, len: i32) -> i32 {
        let len = len.max(0) as usize;
        let text: Vec<u16> = self.native_text[..len].iter().map(|&u| u as u16).collect();
        self.apply_mapping(m, &text)
    }

    /// `applymapping`: `txt` (UTF-16) through the mapping into
    /// `mapped_text`; the number of UTF-16 units written, or 0 on an error.
    ///
    /// The output buffer is C's: `txtLen * 2 + 32` bytes at least, kept
    /// between calls (`Host::mapping_out_length`), and grown by as much and
    /// the conversion started again while TECkit says it is full. C's
    /// `mappedtext` grows with it; here the result is copied into the
    /// `mapped_text` array, which grows to fit up to the
    /// `mapped_text_size + 1` units reserved for it (`changes/ext.ch`, the
    /// bound `native_text` has too).
    pub(crate) fn apply_mapping(&mut self, m: i32, txt: &[u16]) -> i32 {
        let Some(map) = self.mapping(m) else {
            return 0;
        };
        let input: Vec<u8> = txt.iter().flat_map(|u| u.to_ne_bytes()).collect();
        let step = (txt.len() as u64 * 2 + 32) as u32;
        if u64::from(self.host.mapping_out_length) < u64::from(step) {
            self.host.mapping_out_length = step;
        }
        loop {
            let mut out = vec![0u8; self.host.mapping_out_length as usize];
            let (mut in_used, mut out_used) = (0u32, 0u32);
            let conv = map.0.lock().unwrap_or_else(|e| e.into_inner());
            // SAFETY: a live converter; the buffers are as long as said.
            let status = unsafe {
                let s = teckit::TECkit_ConvertBuffer(
                    conv.0,
                    input.as_ptr(),
                    input.len() as u32,
                    &mut in_used,
                    out.as_mut_ptr(),
                    out.len() as u32,
                    &mut out_used,
                    1,
                );
                teckit::TECkit_ResetConverter(conv.0);
                s
            };
            match status {
                teckit::kStatus_NoError => {
                    let n = out_used as usize / 2;
                    if n > self.mapped_text.len() {
                        self.mapped_text.resize_len(n);
                    }
                    let dst = self.mapped_text.slice_mut(0, n);
                    for (d, u) in dst.iter_mut().zip(out[..2 * n].as_chunks::<2>().0) {
                        *d = i32::from(u16::from_ne_bytes(*u));
                    }
                    return n as i32;
                }
                teckit::kStatus_OutputBufferFull => {
                    self.host.mapping_out_length = self.host.mapping_out_length.wrapping_add(step);
                }
                _ => return 0,
            }
        }
    }

    /// XeTeX_ext.c's `apply_normalization` (`\XeTeXinputnormalization`
    /// 1: NFC, 2: NFD) of an input line's UTF-32 `text`, without its
    /// writing into `buffer`: the normalized characters, or None where C
    /// calls `buffer_overflow` (TECkit's status is not `NoError`, which
    /// includes a result longer than `room`, C's `bufsize - first`, the
    /// room for it in `buffer`). The caller stores the result at `first`
    /// and sets `last`.
    ///
    /// As in C, one converter per form is made on first use and kept for
    /// the run (`Host::normalizers`, C's `static normalizers[2]`), and
    /// reset after each conversion. If TECkit cannot make one, C prints
    /// "! Failed to create normalizer: error code = N" and exits with 1;
    /// so does this.
    pub fn normalize_utf32(&mut self, text: &[u32], nfd: bool, room: usize) -> Option<Vec<u32>> {
        let slot = usize::from(nfd);
        let cnv = match self.host.normalizers[slot].clone() {
            Some(c) => c,
            None => match Mapping::normalizer(nfd) {
                Ok(m) => {
                    let m = Arc::new(m);
                    self.host.normalizers[slot] = Some(m.clone());
                    m
                }
                Err(status) => {
                    eprintln!(
                        "! Failed to create normalizer: error code = {}",
                        status as i32
                    );
                    crate::system::exit_process(self, 1);
                }
            },
        };
        let input: Vec<u8> = text.iter().flat_map(|c| c.to_ne_bytes()).collect();
        let mut out = vec![0u8; room.saturating_mul(4)];
        let (mut in_used, mut out_used) = (0u32, 0u32);
        let conv = cnv.0.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: a live converter; the buffers are as long as said.
        let status = unsafe {
            let s = teckit::TECkit_ConvertBuffer(
                conv.0,
                input.as_ptr(),
                input.len() as u32,
                &mut in_used,
                out.as_mut_ptr(),
                out.len() as u32,
                &mut out_used,
                1,
            );
            teckit::TECkit_ResetConverter(conv.0);
            s
        };
        if status != teckit::kStatus_NoError {
            return None;
        }
        Some(
            out[..out_used as usize / 4 * 4]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| u32::from_ne_bytes(*b))
                .collect(),
        )
    }

    /// The TECkit converter of handle `m`.
    fn mapping(&self, m: i32) -> Option<Arc<Mapping>> {
        match self.host.handles.get(m)? {
            Object::Other(o) => o.clone().downcast::<Mapping>().ok(),
            _ => None,
        }
    }

    // ---- glyph-info arrays: handles of `Host::handles` (state.rs) --------

    /// xetex.web's `libc_free(native_glyph_info_ptr(p))`.
    pub fn free_glyph_info(&mut self, h: i32) {
        self.host.handles.free(h);
    }
    /// xetex.web's copy of a glyph-info array (`xmalloc_array` and
    /// `memcpy`): a new handle for the same glyphs. The arrays are never
    /// changed in place, so the copy shares them.
    pub fn copy_glyph_info(&mut self, h: i32) -> i32 {
        match self.host.handles.get(h).cloned() {
            Some(o) => self.host.handles.alloc(o),
            None => 0,
        }
    }

    // ---- XeTeX_pic.c and trans.c ------------------------------------------

    /// `pic_path_byte(p, i)`: byte `i` of the path stored after a picture
    /// node's `pic_node_size` words, eight to a word.
    pub fn pic_path_byte(&mut self, p: i32, i: i32) -> i32 {
        let w = self.mem[(p + crate::generated::consts::pic_node_size + i / 8) as usize];
        ((w.to_bits() >> (8 * (i % 8))) & 0xFF) as i32
    }
    #[allow(non_snake_case)]
    pub fn D2Fix(&mut self, d: f64) -> i32 {
        (d * 65536.0 + 0.5) as i32
    }
    #[allow(non_snake_case)]
    pub fn Fix2D(&mut self, f: i32) -> f64 {
        f as f64 / 65536.0
    }
    pub fn make_identity(&mut self, t: &mut transform) {
        *t = transform {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            x: 0.0,
            y: 0.0,
        };
    }
    pub fn make_scale(&mut self, t: &mut transform, xs: f64, ys: f64) {
        *t = transform {
            a: xs,
            b: 0.0,
            c: 0.0,
            d: ys,
            x: 0.0,
            y: 0.0,
        };
    }
    pub fn make_translation(&mut self, t: &mut transform, dx: f64, dy: f64) {
        *t = transform {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            x: dx,
            y: dy,
        };
    }
    pub fn make_rotation(&mut self, t: &mut transform, a: f64) {
        *t = transform {
            a: a.cos(),
            b: a.sin(),
            c: -a.sin(),
            d: a.cos(),
            x: 0.0,
            y: 0.0,
        };
    }
    pub fn transform_point(&mut self, p: &mut real_point, t: &mut transform) {
        // Computed in double, stored into C's `float` point.
        let r = real_point {
            x: crate::pic::round_f32(t.a * p.x + t.c * p.y + t.x),
            y: crate::pic::round_f32(t.b * p.x + t.d * p.y + t.y),
        };
        *p = r;
    }
    pub fn transform_concat(&mut self, t1: &mut transform, t2: &mut transform) {
        let r = transform {
            a: t1.a * t2.a + t1.b * t2.c + 0.0 * t2.x,
            b: t1.a * t2.b + t1.b * t2.d + 0.0 * t2.y,
            c: t1.c * t2.a + t1.d * t2.c + 0.0 * t2.x,
            d: t1.c * t2.b + t1.d * t2.d + 0.0 * t2.y,
            x: t1.x * t2.a + t1.y * t2.c + 1.0 * t2.x,
            y: t1.x * t2.b + t1.y * t2.d + 1.0 * t2.y,
        };
        *t1 = r;
    }

    // ---- texmfmp.c: time, files, MD5 --------------------------------------

    /// `initstarttime` (texmfmp.c): `SOURCE_DATE_EPOCH`, else the clock. An
    /// invalid `SOURCE_DATE_EPOCH` (one `strtoull` does not read whole,
    /// `flashtex_engine::pdftex::utils::parse_source_date_epoch`) is
    /// kpathsea's `FATAL1`, as in pdfTeX: `<argv[0]>: fatal: ...` on stderr
    /// and exit status 1.
    pub fn init_start_time(&mut self) {
        if self.host.start.is_none() {
            if let Some(v) = std::env::var_os("SOURCE_DATE_EPOCH") {
                if flashtex_engine::pdftex::utils::parse_source_date_epoch(v.as_encoded_bytes())
                    .is_none()
                {
                    // As bytes: a non-UTF-8 value reaches stderr unchanged.
                    use std::io::Write;
                    let mut m = Vec::with_capacity(128);
                    m.extend_from_slice(flashtex_engine::system::invocation_name().as_bytes());
                    m.extend_from_slice(
                        b": fatal: invalid epoch-seconds-timezone value for environment \
                          variable $SOURCE_DATE_EPOCH: ",
                    );
                    m.extend_from_slice(v.as_encoded_bytes());
                    m.extend_from_slice(b".\n");
                    let _ = std::io::stderr().write_all(&m);
                    crate::system::exit_process(self, 1);
                }
            }
        }
        let _ = self.start_time();
    }

    /// `get_seconds_and_micros` (texmfmp.c). A run with a pinned clock
    /// (`Host::clock`) reads it the first time (its start time, which seeds
    /// the random numbers), and the system's clock after that
    /// (`\pdfelapsedtime`), as the pdfTeX engine's resident runs do.
    pub fn seconds_and_micros(&mut self, s: &mut i32, m: &mut i32) {
        if std::mem::take(&mut self.host.seed_pending) {
            if let Some((cs, cm)) = self.host.clock {
                *s = cs as i32;
                *m = cm;
                return;
            }
        }
        let d = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        *s = d.as_secs() as i32;
        *m = d.subsec_micros() as i32;
    }

    /// `get_date_and_time` (texmfmp.c): the time in UTC of
    /// `SOURCE_DATE_EPOCH` (or of now) if `FORCE_SOURCE_DATE=1`, else the
    /// local time now.
    pub fn date_and_time(&mut self, t: &mut i32, d: &mut i32, m: &mut i32, y: &mut i32) {
        // A hot spare stops here, at the reading after the format is loaded
        // (the first is `tex_body`'s initialization's, before it), until its
        // compile comes (`crate::host::spare`): nothing the document decides
        // has been read yet, and the clock is read after.
        #[cfg(unix)]
        if self.ready_already == 314159 {
            if let Some(fd) = self.host.spare_go.take() {
                crate::host::spare::wait(self, fd);
            }
        }
        // Any other value than empty, `0` or `1` is warned about, at each
        // call (kpathsea's `WARNING1`, no program name), as texmfmp.c does.
        let fsd = std::env::var_os("FORCE_SOURCE_DATE");
        let forced = fsd.as_deref().is_some_and(|v| v == "1");
        if let Some(v) = fsd
            .as_deref()
            .filter(|v| !forced && !v.is_empty() && *v != "0")
        {
            // As bytes: a non-UTF-8 value reaches stderr unchanged.
            use std::io::Write;
            let mut m = Vec::with_capacity(128);
            m.extend_from_slice(
                b"warning: invalid value (expected 0 or 1) for environment variable \
                  $FORCE_SOURCE_DATE: ",
            );
            m.extend_from_slice(v.as_encoded_bytes());
            m.extend_from_slice(b".\n");
            let _ = std::io::stderr().write_all(&m);
        }
        let tm = if forced {
            flashtex_engine::os::broken_down(self.start_time(), true)
        } else {
            flashtex_engine::os::broken_down(self.clock_secs(), false)
        };
        *t = tm.tm_hour * 60 + tm.tm_min;
        *d = tm.tm_mday;
        *m = tm.tm_mon + 1;
        *y = tm.tm_year + 1900;
    }

    /// Append ASCII bytes to the pool (`strpool[poolptr++] = (uint16_t)c`).
    fn pool_append_ascii(&mut self, s: &[u8]) {
        for &c in s {
            self.str_pool[self.pool_ptr as usize] = c as i32;
            self.pool_ptr += 1;
        }
    }

    /// `getcreationdate` (texmfmp.c).
    pub fn getcreationdate(&mut self) {
        let s = self.start_time_str();
        if self.pool_ptr as usize + s.len() >= crate::generated::consts::pool_size as usize {
            self.pool_ptr = crate::generated::consts::pool_size;
            return;
        }
        self.pool_append_ascii(&s);
    }

    /// `find_input_file` (texmfmp.c, XeTeX's): string `s` as UTF-8, looked
    /// for in `-output-directory`, then as a TeX input. `gettexstring` makes
    /// a C string, so the name ends at a NUL (`\filesize{b^^@zz}` is
    /// `b.tex`'s size).
    fn find_input_file(&mut self, s: i32) -> Option<String> {
        let name = crate::system::tex_string_utf8(self, s);
        let name = name.split(|&b| b == 0).next().unwrap_or_default();
        let name = String::from_utf8_lossy(name).into_owned();
        flashtex_engine::system::find_input(&name)
    }

    /// `getfilemoddate` (texmfmp.c).
    pub fn getfilemoddate(&mut self, s: i32) {
        let Some(path) = self.find_input_file(s) else {
            return;
        };
        flashtex_engine::system::recorder_record_input(&path);
        let Ok(meta) = std::fs::metadata(&path) else {
            return;
        };
        let t = meta
            .modified()
            .ok()
            .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        // the read journal: the time read (S₀'s key, as the pdfTeX
        // engine's `getfilemoddate` notes it)
        flashtex_engine::system::note_stamp(&path, t);
        let s = flashtex_engine::pdftex::utils::make_pdf_time(t, force_source_date());
        if self.pool_ptr as usize + s.len() >= crate::generated::consts::pool_size as usize {
            self.pool_ptr = crate::generated::consts::pool_size;
        } else {
            self.pool_append_ascii(&s);
        }
    }

    /// `getfilesize` (texmfmp.c).
    pub fn getfilesize(&mut self, s: i32) {
        let Some(path) = self.find_input_file(s) else {
            return;
        };
        flashtex_engine::system::recorder_record_input(&path);
        let Ok(meta) = std::fs::metadata(&path) else {
            return;
        };
        // the read journal: the length read
        flashtex_engine::system::note_size_read(&path);
        let b = meta.len().to_string().into_bytes();
        if self.pool_ptr as usize + b.len() >= crate::generated::consts::pool_size as usize {
            self.pool_ptr = crate::generated::consts::pool_size;
        } else {
            self.pool_append_ascii(&b);
        }
    }

    /// `getfiledump` (texmfmp.c): `len` bytes from `offset`, in hex.
    pub fn getfiledump(&mut self, s: i32, offset: i32, len: i32) {
        if len == 0 {
            return;
        }
        let size = crate::generated::consts::pool_size;
        if self.pool_ptr + 2 * len + 1 >= size {
            self.pool_ptr = size;
            return;
        }
        let Some(path) = self.find_input_file(s) else {
            return;
        };
        let Ok(data) = std::fs::read(&path) else {
            return;
        };
        // (texmfmp.c: once the file is open)
        flashtex_engine::system::recorder_record_input(&path);
        // the read journal: all of the file, read at once
        flashtex_engine::system::note_whole_read(&path);
        if offset < 0 {
            return;
        }
        let from = (offset as usize).min(data.len());
        let to = (from + len as usize).min(data.len());
        let hex: Vec<u8> = data[from..to]
            .iter()
            .flat_map(|b| format!("{b:02X}").into_bytes())
            .collect();
        self.pool_append_ascii(&hex);
    }

    /// `getmd5sum` (texmfmp.c): of a file, or of a string as UTF-8.
    pub fn getmd5sum(&mut self, s: i32, is_file: bool) {
        let digest = if is_file {
            let Some(path) = self.find_input_file(s) else {
                return;
            };
            let Ok(data) = std::fs::read(&path) else {
                return;
            };
            // (texmfmp.c: once the file is open)
            flashtex_engine::system::recorder_record_input(&path);
            flashtex_engine::system::note_whole_read(&path);
            flashtex_engine::pdftex::md5::digest(&data)
        } else {
            // XeTeX hashes `gettexstring(s)` up to `strlen`: a string
            // holding `^^@` is hashed up to it (`\mdfivesum{a^^@b}` is the
            // MD5 of "a" in TeX Live 2026's xetex)
            let bytes = crate::system::tex_string_utf8(self, s);
            let bytes = bytes.split(|&b| b == 0).next().unwrap_or_default();
            flashtex_engine::pdftex::md5::digest(bytes)
        };
        if self.pool_ptr + 32 >= crate::generated::consts::pool_size {
            return;
        }
        let hex: Vec<u8> = digest
            .iter()
            .flat_map(|b| format!("{b:02X}").into_bytes())
            .collect();
        self.pool_append_ascii(&hex);
    }
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

impl Globals {
    /// texmfmp.c's `start_time`: `SOURCE_DATE_EPOCH`, else the clock, read
    /// once per run (`Host::start`).
    fn start_time(&mut self) -> i64 {
        if let Some((t, _)) = self.host.start.as_ref() {
            return *t;
        }
        // (as `strtoull` reads it; an invalid value has stopped the run,
        // `init_start_time`)
        let (t, sde) = match std::env::var_os("SOURCE_DATE_EPOCH") {
            Some(v) => (
                flashtex_engine::pdftex::utils::parse_source_date_epoch(v.as_encoded_bytes())
                    .unwrap_or(0),
                true,
            ),
            None => (self.clock_secs(), false),
        };
        let s = flashtex_engine::pdftex::utils::make_pdf_time(t, sde);
        self.host.start = Some((t, s));
        t
    }

    /// The time now: the pinned clock (`Host::clock`: a resident engine's
    /// session clock, DESIGN.md §4.5), else the system's.
    fn clock_secs(&self) -> i64 {
        match self.host.clock {
            Some((s, _)) => s,
            None => now_secs(),
        }
    }

    /// texmfmp.c's `start_time_str`: the start time as a PDF date.
    fn start_time_str(&mut self) -> Vec<u8> {
        self.start_time();
        self.host
            .start
            .as_ref()
            .map(|s| s.1.clone())
            .unwrap_or_default()
    }
}

/// Whether `FORCE_SOURCE_DATE` and `SOURCE_DATE_EPOCH` are both set.
fn force_source_date() -> bool {
    std::env::var("FORCE_SOURCE_DATE").map(|v| v == "1") == Ok(true)
        && std::env::var_os("SOURCE_DATE_EPOCH").is_some()
}
