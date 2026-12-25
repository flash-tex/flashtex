//! XeTeXLayoutInterface.cpp's Graphite feature queries (`countGraphiteFeatures`
//! to `findGraphiteFeatureSettingNamed`) and XeTeX_ext.c's
//! `findGraphiteFeature` and `readFeatureNumber`, over the `gr_face` that
//! HarfBuzz makes for a font with Graphite tables (`hb_graphite2_face_get_gr_face`,
//! third_party/graphite2). A port of TeX Live 2026's code (MIT,
//! third_party/xetex/COPYING).
//!
//! The C's integer conversions are kept: a feature index or id passes
//! through `uint32_t` and Graphite2's `gr_uint16`, a setting value is
//! Graphite2's `gr_int16` sign-extended, and a name is matched by
//! `strncmp(label, name, namelength)` (the label starts with the name).
//! Where the C would dereference a NULL label (a font without a `name`
//! table), no feature matches here.

use super::font_inst::FontInst;
use crate::fontlibs::{gr, hb};
use std::ffi::{c_void, CStr};

/// Graphite2's face of a font with Graphite tables, borrowed from the
/// HarfBuzz face that owns it (`hb_graphite2_face_get_gr_face`).
#[derive(Clone, Copy)]
pub struct Face<'a> {
    ptr: *const gr::gr_face,
    _font: std::marker::PhantomData<&'a FontInst>,
}

impl<'a> Face<'a> {
    /// The face of `font`; `None` when it has no Graphite tables (the C's
    /// NULL `grFace`, for which every query answers 0, -1 or nothing).
    pub fn of(font: &'a FontInst) -> Option<Face<'a>> {
        // SAFETY: a live HarfBuzz face; HarfBuzz owns the result, which
        // lives as long as the font.
        let ptr = unsafe { hb::hb_graphite2_face_get_gr_face(font.hb_face()) };
        (!ptr.is_null()).then_some(Face {
            ptr,
            _font: std::marker::PhantomData,
        })
    }
}

/// `tag_from_lang`: the language's string as a tag (its first four bytes,
/// padded with spaces). A language HarfBuzz could not read (none given:
/// `hb_language_to_string` answers NULL, where the C's `strlen` would
/// fault) gives 0, Graphite2's "the default features".
fn tag_from_lang(language: hb::hb_language_t) -> u32 {
    // SAFETY: HarfBuzz's interned, NUL-terminated language string.
    unsafe {
        let s = hb::hb_language_to_string(language);
        if s.is_null() {
            return 0;
        }
        let len = CStr::from_ptr(s).to_bytes().len();
        hb::hb_tag_from_string(s, len as i32)
    }
}

/// A label Graphite2 returned (UTF-8, NUL-terminated, `malloc`ed), copied
/// and freed (`gr_label_destroy`).
fn take_label(p: *mut c_void) -> Option<Vec<u8>> {
    if p.is_null() {
        return None;
    }
    // SAFETY: a NUL-terminated string Graphite2 allocated for the caller.
    unsafe {
        let v = CStr::from_ptr(p as *const _).to_bytes().to_vec();
        gr::gr_label_destroy(p);
        Some(v)
    }
}

/// `strncmp(label, name, namelength) == 0`, `namelength` being `name`'s
/// length or, for `None`, unbounded (the C's `size_t` -1: see
/// [`find_feature`]).
fn label_matches(label: &[u8], name: &[u8], bounded: bool) -> bool {
    if bounded {
        // Equal over the first `name.len()` bytes, the label's NUL
        // counting as a byte.
        let n = name.len();
        let l = label.len().min(n);
        label[..l] == name[..l] && (l == n || name[l] == 0)
    } else {
        label == name
    }
}

fn fref_label(f: *const gr::gr_feature_ref) -> Option<Vec<u8>> {
    let mut len: gr::gr_uint32 = 0;
    let mut lang: gr::gr_uint16 = 0x409;
    // SAFETY: a feature of a live face (or NULL, which Graphite2 refuses).
    take_label(unsafe { gr::gr_fref_label(f, &mut lang, gr::gr_utf8, &mut len) })
}

fn fref_value_label(f: *const gr::gr_feature_ref, i: u16) -> Option<Vec<u8>> {
    let mut len: gr::gr_uint32 = 0;
    let mut lang: gr::gr_uint16 = 0x409;
    // SAFETY: as `fref_label`; Graphite2 checks `i`.
    take_label(unsafe { gr::gr_fref_value_label(f, i, &mut lang, gr::gr_utf8, &mut len) })
}

/// `countGraphiteFeatures`.
pub fn count_features(face: Option<Face>) -> u32 {
    let Some(Face { ptr: face, .. }) = face else {
        return 0;
    };
    // SAFETY: a live face.
    unsafe { gr::gr_face_n_fref(face) as u32 }
}

/// `getGraphiteFeatureCode`.
pub fn feature_code(face: Option<Face>, index: u32) -> u32 {
    let Some(Face { ptr: face, .. }) = face else {
        return 0;
    };
    // SAFETY: a live face; Graphite2 checks the index.
    unsafe { gr::gr_fref_id(gr::gr_face_fref(face, index as u16)) }
}

/// `countGraphiteFeatureSettings`.
pub fn count_feature_settings(face: Option<Face>, feature_id: u32) -> u32 {
    let Some(Face { ptr: face, .. }) = face else {
        return 0;
    };
    // SAFETY: a live face; a NULL feature gives 0.
    unsafe { gr::gr_fref_n_values(gr::gr_face_find_fref(face, feature_id)) as u32 }
}

/// `getGraphiteFeatureSettingCode`: Graphite2's `gr_int16` through the C's
/// `uint32_t`, read back as TeX's integer.
pub fn feature_setting_code(face: Option<Face>, feature_id: u32, index: u32) -> i32 {
    let Some(Face { ptr: face, .. }) = face else {
        return 0;
    };
    // SAFETY: as above.
    unsafe {
        let f = gr::gr_face_find_fref(face, feature_id);
        gr::gr_fref_value(f, index as u16) as i32
    }
}

/// `getGraphiteFeatureDefaultSetting`, for the engine's language.
pub fn feature_default_setting(
    face: Option<Face>,
    language: hb::hb_language_t,
    feature_id: u32,
) -> u32 {
    let Some(Face { ptr: face, .. }) = face else {
        return 0;
    };
    // SAFETY: as above. The C leaks the feature values; they are freed here.
    unsafe {
        let f = gr::gr_face_find_fref(face, feature_id);
        let vals = gr::gr_face_featureval_for_lang(face, tag_from_lang(language));
        let v = gr::gr_fref_feature_value(f, vals) as u32;
        gr::gr_featureval_destroy(vals);
        v
    }
}

/// `getGraphiteFeatureLabel`.
pub fn feature_label(face: Option<Face>, feature_id: u32) -> Option<Vec<u8>> {
    let Face { ptr: face, .. } = face?;
    // SAFETY: as above.
    fref_label(unsafe { gr::gr_face_find_fref(face, feature_id) })
}

/// `getGraphiteFeatureSettingLabel`: the label of the setting whose value
/// is `setting_id` (compared as the C compares `uint32_t` with a promoted
/// `gr_int16`).
pub fn feature_setting_label(
    face: Option<Face>,
    feature_id: u32,
    setting_id: u32,
) -> Option<Vec<u8>> {
    let Face { ptr: face, .. } = face?;
    // SAFETY: as above.
    unsafe {
        let f = gr::gr_face_find_fref(face, feature_id);
        for i in 0..gr::gr_fref_n_values(f) {
            if setting_id == gr::gr_fref_value(f, i) as i32 as u32 {
                return fref_value_label(f, i);
            }
        }
    }
    None
}

/// `findGraphiteFeatureNamed`: the id of the first feature whose label
/// starts with `name`, or -1.
pub fn find_feature_named(face: Option<Face>, name: &[u8]) -> i64 {
    find_feature_named_as(face, name, true)
}

fn find_feature_named_as(face: Option<Face>, name: &[u8], bounded: bool) -> i64 {
    let Some(Face { ptr: face, .. }) = face else {
        return -1;
    };
    // SAFETY: as above.
    unsafe {
        for i in 0..gr::gr_face_n_fref(face) {
            let f = gr::gr_face_fref(face, i);
            if fref_label(f).is_some_and(|l| label_matches(&l, name, bounded)) {
                return gr::gr_fref_id(f) as i64;
            }
        }
    }
    -1
}

/// `findGraphiteFeatureSettingNamed`: the value of the first setting of
/// feature `id` whose label starts with `name`, or -1.
pub fn find_feature_setting_named(face: Option<Face>, id: u32, name: &[u8]) -> i64 {
    find_feature_setting_named_as(face, id, name, true)
}

fn find_feature_setting_named_as(face: Option<Face>, id: u32, name: &[u8], bounded: bool) -> i64 {
    let Some(Face { ptr: face, .. }) = face else {
        return -1;
    };
    // SAFETY: as above.
    unsafe {
        let f = gr::gr_face_find_fref(face, id);
        for i in 0..gr::gr_fref_n_values(f) {
            if fref_value_label(f, i).is_some_and(|l| label_matches(&l, name, bounded)) {
                return gr::gr_fref_value(f, i) as i64;
            }
        }
    }
    -1
}

/// XeTeX_ext.c's `readFeatureNumber`: `s[start..end]` as "id=setting" in
/// decimal digits, blanks allowed before the `=` and at the end.
pub fn read_feature_number(s: &[u8], start: usize, end: usize) -> Option<(u32, i32)> {
    let at = |k: usize| s.get(k).copied().unwrap_or(0);
    let mut p = start;
    if !at(p).is_ascii_digit() {
        return None;
    }
    let mut f: u32 = 0;
    while at(p).is_ascii_digit() {
        f = f.wrapping_mul(10).wrapping_add((at(p) - b'0') as u32);
        p += 1;
    }
    while at(p) == b' ' || at(p) == b'\t' {
        p += 1;
    }
    if at(p) != b'=' {
        return None;
    }
    p += 1;
    if !at(p).is_ascii_digit() {
        return None;
    }
    let mut v: i32 = 0;
    while at(p).is_ascii_digit() {
        v = v.wrapping_mul(10).wrapping_add((at(p) - b'0') as i32);
        p += 1;
    }
    while at(p) == b' ' || at(p) == b'\t' {
        p += 1;
    }
    (p == end).then_some((f, v))
}

/// XeTeX_ext.c's `findGraphiteFeature`: `s[start..end]` as
/// "feature=setting" by the labels of the font's features; the feature's
/// id and the setting's value.
///
/// As in the C, the feature name runs from the first non-blank to the `=`
/// (trailing blanks included) and the setting name from the first
/// non-blank after it to `end`. Without an `=` the C steps past `end` and,
/// its length being -1 as a `size_t`, compares the setting labels with the
/// whole rest of the feature string; so does this.
pub fn find_feature(face: Option<Face>, s: &[u8], start: usize, end: usize) -> Option<(u32, i32)> {
    let at = |k: usize| s.get(k).copied().unwrap_or(0);
    let mut p = start;
    while at(p) == b' ' || at(p) == b'\t' {
        p += 1;
    }
    let mut cp = p;
    while cp < end && at(cp) != b'=' {
        cp += 1;
    }
    let f = find_feature_named(face, s.get(p..cp).unwrap_or(&[])) as u32;
    if f == u32::MAX {
        return None;
    }
    cp += 1;
    while cp < end && (at(cp) == b' ' || at(cp) == b'\t') {
        cp += 1;
    }
    if cp == end {
        // No setting was given.
        return None;
    }
    let v = if cp > end {
        // The rest of the C string after `end`.
        let rest = s.get(cp..).unwrap_or(&[]);
        let rest = &rest[..rest.iter().position(|&b| b == 0).unwrap_or(rest.len())];
        find_feature_setting_named_as(face, f, rest, false)
    } else {
        find_feature_setting_named(face, f, &s[cp..end])
    } as i32;
    if v == -1 {
        return None;
    }
    Some((f, v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strncmp_prefix() {
        assert!(label_matches(b"Ligatures", b"Lig", true));
        assert!(label_matches(b"Lig", b"Lig", true));
        assert!(!label_matches(b"Li", b"Lig", true));
        assert!(label_matches(b"anything", b"", true));
        assert!(!label_matches(b"Ligatures", b"Lig", false));
    }

    #[test]
    fn feature_numbers() {
        let s = b"1234=5 ;x";
        assert_eq!(read_feature_number(s, 0, 7), Some((1234, 5)));
        assert_eq!(read_feature_number(s, 0, 6), None);
        assert_eq!(read_feature_number(b"a=1", 0, 3), None);
        assert_eq!(read_feature_number(b"12 = 3", 0, 6), None);
        assert_eq!(read_feature_number(b"12\t=3", 0, 5), Some((12, 3)));
    }
}
