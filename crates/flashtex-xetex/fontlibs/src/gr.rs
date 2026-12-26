//! Raw FFI to the vendored Graphite2 1.3.14 (third_party/graphite2): the
//! functions XeTeX's C/C++ layer calls (XeTeXLayoutInterface.cpp's Graphite
//! feature queries, XeTeX_ext.c's `gr_label_destroy` and the version
//! banner's `gr_engine_version`). Names are Graphite2's, verbatim
//! (`include/graphite2/Font.h`).
//!
//! Not declared: the segment and slot functions of `initGraphiteBreaking`
//! and `findNextGraphiteBreak`. That breaking needs
//! `hb_graphite2_font_get_gr_font`, which HarfBuzz 12.3.2 always answers
//! with NULL (deprecated since 1.4.2), so `initGraphiteBreaking` returns
//! false and XeTeX breaks with ICU even for `\XeTeXlinebreaklocale "G"`.
#![allow(non_camel_case_types, non_upper_case_globals)]

use std::os::raw::{c_int, c_void};

pub type gr_uint16 = u16;
pub type gr_int16 = i16;
pub type gr_uint32 = u32;
/// `enum gr_encform` (Types.h).
pub type gr_encform = std::os::raw::c_uint;
pub const gr_utf8: gr_encform = 1;

#[repr(C)]
pub struct gr_face {
    _private: [u8; 0],
}
#[repr(C)]
pub struct gr_feature_ref {
    _private: [u8; 0],
}
#[repr(C)]
pub struct gr_feature_val {
    _private: [u8; 0],
}

crate::ffi_functions! {
    pub fn gr_engine_version(n_major: *mut c_int, n_minor: *mut c_int, n_bug_fix: *mut c_int);
    pub fn gr_face_featureval_for_lang(face: *const gr_face, langname: gr_uint32) -> *mut gr_feature_val;
    pub fn gr_face_find_fref(face: *const gr_face, feat_id: gr_uint32) -> *const gr_feature_ref;
    pub fn gr_face_n_fref(face: *const gr_face) -> gr_uint16;
    pub fn gr_face_fref(face: *const gr_face, i: gr_uint16) -> *const gr_feature_ref;
    pub fn gr_fref_feature_value(fref: *const gr_feature_ref, feats: *const gr_feature_val) -> gr_uint16;
    pub fn gr_fref_id(fref: *const gr_feature_ref) -> gr_uint32;
    pub fn gr_fref_n_values(fref: *const gr_feature_ref) -> gr_uint16;
    pub fn gr_fref_value(fref: *const gr_feature_ref, settingno: gr_uint16) -> gr_int16;
    pub fn gr_fref_label(fref: *const gr_feature_ref, lang_id: *mut gr_uint16, utf: gr_encform, length: *mut gr_uint32) -> *mut c_void;
    pub fn gr_fref_value_label(fref: *const gr_feature_ref, settingno: gr_uint16, lang_id: *mut gr_uint16, utf: gr_encform, length: *mut gr_uint32) -> *mut c_void;
    pub fn gr_label_destroy(label: *mut c_void);
    pub fn gr_featureval_destroy(features: *mut gr_feature_val);
}
