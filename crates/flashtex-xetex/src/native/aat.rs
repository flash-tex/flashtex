//! AAT fonts through Core Text (macOS only): XeTeX_mac.c, and the
//! `XETEX_MAC` parts of XeTeX_ext.c that use it.
//!
//! XeTeX on macOS lays out a font it finds by name with Apple Advanced
//! Typography when the font has no OpenType layout (no `GSUB` or `GPOS`
//! table) or when `/AAT` asks for it: Core Text shapes the text (the
//! font's `morx` and `kerx` tables) and gives the metrics. This module
//! makes the same Core Text calls, so a document set with such a font
//! (Times, Menlo, Helvetica Neue, Courier and the other system fonts)
//! matches `xelatex` on the same Mac. XeTeX's C is MIT-licensed
//! (third_party/xetex/COPYING); each function names the routine it ports.
//!
//! A font is the string attributes dictionary `loadAATfont` makes (its
//! `kCTFontAttributeName` is the Core Text font), as XeTeX keeps it in
//! `fontlayoutengine`, plus how it was made ([`AatSpec`]), so that an S0
//! file can make it again.

use super::font_inst::{d2fix, fix2d, FontInst, FtLibrary, GlyphBBox};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Mutex;

#[allow(non_upper_case_globals, non_snake_case, dead_code)]
mod ffi {
    use std::ffi::{c_char, c_void};

    pub type CFTypeRef = *const c_void;
    pub type CFIndex = isize;
    pub type CGFloat = f64;
    pub type Boolean = u8;

    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct CGPoint {
        pub x: CGFloat,
        pub y: CGFloat,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct CGSize {
        pub width: CGFloat,
        pub height: CGFloat,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct CGRect {
        pub origin: CGPoint,
        pub size: CGSize,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    pub struct CGAffineTransform {
        pub a: CGFloat,
        pub b: CGFloat,
        pub c: CGFloat,
        pub d: CGFloat,
        pub tx: CGFloat,
        pub ty: CGFloat,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct CFRange {
        pub location: CFIndex,
        pub length: CFIndex,
    }
    /// Opaque: only their addresses are passed.
    #[repr(C)]
    pub struct CallBacks {
        _private: [u8; 0],
    }

    pub const kCFNumberIntType: CFIndex = 9;
    pub const kCFNumberFloatType: CFIndex = 12;
    pub const kCFNumberDoubleType: CFIndex = 13;
    pub const kCFStringEncodingUTF8: u32 = 0x0800_0100;
    pub const kCFCompareCaseInsensitive: usize = 1;
    pub const kCTFontDefaultOrientation: u32 = 0;
    pub const kCTFontHorizontalOrientation: u32 = 1;
    pub const kCTFontVerticalOrientation: u32 = 2;

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        pub static kCFTypeDictionaryKeyCallBacks: CallBacks;
        pub static kCFTypeDictionaryValueCallBacks: CallBacks;
        pub static kCFTypeArrayCallBacks: CallBacks;
        pub static kCFBooleanTrue: CFTypeRef;

        pub fn CFRelease(cf: CFTypeRef);
        pub fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
        pub fn CFEqual(a: CFTypeRef, b: CFTypeRef) -> Boolean;
        pub fn CFArrayCreateMutable(
            alloc: CFTypeRef,
            capacity: CFIndex,
            callbacks: *const CallBacks,
        ) -> CFTypeRef;
        pub fn CFArrayAppendValue(array: CFTypeRef, value: CFTypeRef);
        pub fn CFArrayGetCount(array: CFTypeRef) -> CFIndex;
        pub fn CFArrayGetValueAtIndex(array: CFTypeRef, i: CFIndex) -> CFTypeRef;
        pub fn CFDictionaryCreateMutable(
            alloc: CFTypeRef,
            capacity: CFIndex,
            keys: *const CallBacks,
            values: *const CallBacks,
        ) -> CFTypeRef;
        pub fn CFDictionaryCreate(
            alloc: CFTypeRef,
            keys: *const CFTypeRef,
            values: *const CFTypeRef,
            n: CFIndex,
            key_callbacks: *const CallBacks,
            value_callbacks: *const CallBacks,
        ) -> CFTypeRef;
        pub fn CFDictionaryAddValue(dict: CFTypeRef, key: CFTypeRef, value: CFTypeRef);
        pub fn CFDictionaryGetValue(dict: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
        pub fn CFDictionaryGetValueIfPresent(
            dict: CFTypeRef,
            key: CFTypeRef,
            value: *mut CFTypeRef,
        ) -> Boolean;
        pub fn CFNumberCreate(alloc: CFTypeRef, ty: CFIndex, value: *const c_void) -> CFTypeRef;
        pub fn CFNumberGetValue(number: CFTypeRef, ty: CFIndex, value: *mut c_void) -> Boolean;
        pub fn CFNumberCompare(a: CFTypeRef, b: CFTypeRef, context: *mut c_void) -> CFIndex;
        pub fn CFBooleanGetValue(b: CFTypeRef) -> Boolean;
        pub fn CFStringCreateWithBytes(
            alloc: CFTypeRef,
            bytes: *const u8,
            n: CFIndex,
            encoding: u32,
            external: Boolean,
        ) -> CFTypeRef;
        pub fn CFStringCreateWithCharacters(
            alloc: CFTypeRef,
            chars: *const u16,
            n: CFIndex,
        ) -> CFTypeRef;
        pub fn CFStringGetLength(s: CFTypeRef) -> CFIndex;
        pub fn CFStringGetCharacters(s: CFTypeRef, range: CFRange, buf: *mut u16);
        pub fn CFStringGetCString(
            s: CFTypeRef,
            buf: *mut c_char,
            size: CFIndex,
            encoding: u32,
        ) -> Boolean;
        pub fn CFStringCompare(a: CFTypeRef, b: CFTypeRef, options: usize) -> CFIndex;
        pub fn CFURLCreateFromFileSystemRepresentation(
            alloc: CFTypeRef,
            buf: *const u8,
            len: CFIndex,
            is_directory: Boolean,
        ) -> CFTypeRef;
        pub fn CFURLGetFileSystemRepresentation(
            url: CFTypeRef,
            resolve: Boolean,
            buf: *mut u8,
            max: CFIndex,
        ) -> Boolean;
        pub fn CFAttributedStringCreate(
            alloc: CFTypeRef,
            s: CFTypeRef,
            attributes: CFTypeRef,
        ) -> CFTypeRef;
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        pub fn CGColorCreateGenericRGB(r: CGFloat, g: CGFloat, b: CGFloat, a: CGFloat)
            -> CFTypeRef;
        pub fn CGColorGetComponents(color: CFTypeRef) -> *const CGFloat;
        pub fn CGColorRelease(color: CFTypeRef);
        pub fn CGFontGetNumberOfGlyphs(font: CFTypeRef) -> usize;
        pub fn CGFontCopyGlyphNameForGlyph(font: CFTypeRef, glyph: u16) -> CFTypeRef;
        pub fn CGFontRelease(font: CFTypeRef);
    }

    #[link(name = "CoreText", kind = "framework")]
    extern "C" {
        pub static kCTFontAttributeName: CFTypeRef;
        pub static kCTVerticalFormsAttributeName: CFTypeRef;
        pub static kCTForegroundColorAttributeName: CFTypeRef;
        pub static kCTKernAttributeName: CFTypeRef;
        pub static kCTFontFeatureTypeIdentifierKey: CFTypeRef;
        pub static kCTFontFeatureTypeNameKey: CFTypeRef;
        pub static kCTFontFeatureTypeSelectorsKey: CFTypeRef;
        pub static kCTFontFeatureTypeExclusiveKey: CFTypeRef;
        pub static kCTFontFeatureSelectorIdentifierKey: CFTypeRef;
        pub static kCTFontFeatureSelectorNameKey: CFTypeRef;
        pub static kCTFontFeatureSelectorDefaultKey: CFTypeRef;
        pub static kCTFontFeatureSettingsAttribute: CFTypeRef;
        pub static kCTFontOrientationAttribute: CFTypeRef;
        pub static kCTFontCascadeListAttribute: CFTypeRef;
        pub static kCTFontURLAttribute: CFTypeRef;
        pub static kCTFontNameAttribute: CFTypeRef;
        pub static kCTFontPostScriptNameKey: CFTypeRef;

        pub fn CTFontManagerCreateFontDescriptorsFromURL(url: CFTypeRef) -> CFTypeRef;
        pub fn CTFontDescriptorCopyAttribute(desc: CFTypeRef, attr: CFTypeRef) -> CFTypeRef;
        pub fn CTFontDescriptorCreateWithAttributes(attrs: CFTypeRef) -> CFTypeRef;
        pub fn CTFontDescriptorCreateWithNameAndSize(name: CFTypeRef, size: CGFloat) -> CFTypeRef;
        pub fn CTFontCreateWithFontDescriptor(
            desc: CFTypeRef,
            size: CGFloat,
            matrix: *const CGAffineTransform,
        ) -> CFTypeRef;
        pub fn CTFontCreateCopyWithAttributes(
            font: CFTypeRef,
            size: CGFloat,
            matrix: *const CGAffineTransform,
            attributes: CFTypeRef,
        ) -> CFTypeRef;
        pub fn CTFontCopyFeatures(font: CFTypeRef) -> CFTypeRef;
        pub fn CTFontGetAscent(font: CFTypeRef) -> CGFloat;
        pub fn CTFontGetDescent(font: CFTypeRef) -> CGFloat;
        pub fn CTFontGetXHeight(font: CFTypeRef) -> CGFloat;
        pub fn CTFontGetCapHeight(font: CFTypeRef) -> CGFloat;
        pub fn CTFontGetSlantAngle(font: CFTypeRef) -> CGFloat;
        pub fn CTFontGetSize(font: CFTypeRef) -> CGFloat;
        pub fn CTFontGetMatrix(font: CFTypeRef) -> CGAffineTransform;
        pub fn CTFontGetGlyphCount(font: CFTypeRef) -> CFIndex;
        pub fn CTFontGetBoundingRectsForGlyphs(
            font: CFTypeRef,
            orientation: u32,
            glyphs: *const u16,
            rects: *mut CGRect,
            n: CFIndex,
        ) -> CGRect;
        pub fn CTFontGetAdvancesForGlyphs(
            font: CFTypeRef,
            orientation: u32,
            glyphs: *const u16,
            advances: *mut CGSize,
            n: CFIndex,
        ) -> f64;
        pub fn CTFontGetGlyphsForCharacters(
            font: CFTypeRef,
            chars: *const u16,
            glyphs: *mut u16,
            n: CFIndex,
        ) -> bool;
        pub fn CTFontGetGlyphWithName(font: CFTypeRef, name: CFTypeRef) -> u16;
        pub fn CTFontCopyGraphicsFont(font: CFTypeRef, attributes: *mut CFTypeRef) -> CFTypeRef;
        pub fn CTFontCopyName(font: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
        pub fn CTFontCopyAttribute(font: CFTypeRef, attribute: CFTypeRef) -> CFTypeRef;
        pub fn CTTypesetterCreateWithAttributedString(s: CFTypeRef) -> CFTypeRef;
        pub fn CTTypesetterCreateLine(typesetter: CFTypeRef, range: CFRange) -> CFTypeRef;
        pub fn CTLineCreateJustifiedLine(line: CFTypeRef, factor: CGFloat, width: f64)
            -> CFTypeRef;
        pub fn CTLineGetGlyphRuns(line: CFTypeRef) -> CFTypeRef;
        pub fn CTLineGetGlyphCount(line: CFTypeRef) -> CFIndex;
        pub fn CTRunGetGlyphCount(run: CFTypeRef) -> CFIndex;
        pub fn CTRunGetAttributes(run: CFTypeRef) -> CFTypeRef;
        pub fn CTRunGetTypographicBounds(
            run: CFTypeRef,
            range: CFRange,
            ascent: *mut CGFloat,
            descent: *mut CGFloat,
            leading: *mut CGFloat,
        ) -> f64;
        pub fn CTRunGetGlyphs(run: CFTypeRef, range: CFRange, buf: *mut u16);
        pub fn CTRunGetPositions(run: CFTypeRef, range: CFRange, buf: *mut CGPoint);
        pub fn CTRunGetAdvances(run: CFTypeRef, range: CFRange, buf: *mut CGSize);
    }
}

use ffi::*;

/// An owned Core Foundation object (released on drop).
struct Cf(CFTypeRef);

impl Cf {
    /// Take ownership of a "Create"/"Copy" result; None for NULL.
    fn new(r: CFTypeRef) -> Option<Cf> {
        (!r.is_null()).then_some(Cf(r))
    }
}

impl Drop for Cf {
    fn drop(&mut self) {
        // SAFETY: an object this wrapper owns one reference to.
        unsafe { CFRelease(self.0) }
    }
}

fn number_i32(n: i32) -> Cf {
    // SAFETY: a valid int for the call.
    Cf(unsafe {
        CFNumberCreate(
            std::ptr::null(),
            kCFNumberIntType,
            &n as *const i32 as *const c_void,
        )
    })
}

fn int_of(n: CFTypeRef) -> Option<i32> {
    if n.is_null() {
        return None;
    }
    let mut v: i32 = -1;
    // SAFETY: a CFNumber.
    unsafe { CFNumberGetValue(n, kCFNumberIntType, &mut v as *mut i32 as *mut c_void) };
    Some(v)
}

/// A UTF-8 CFString of `bytes` (NULL if they are not UTF-8, as in C).
fn cfstring(bytes: &[u8]) -> Option<Cf> {
    // SAFETY: `bytes` is valid for its length.
    Cf::new(unsafe {
        CFStringCreateWithBytes(
            std::ptr::null(),
            bytes.as_ptr(),
            bytes.len() as CFIndex,
            kCFStringEncodingUTF8,
            0,
        )
    })
}

fn utf16_of(s: CFTypeRef) -> Vec<u16> {
    // SAFETY: a CFString; the buffer holds its length.
    unsafe {
        let len = CFStringGetLength(s);
        let mut buf = vec![0u16; len.max(0) as usize];
        CFStringGetCharacters(
            s,
            CFRange {
                location: 0,
                length: len,
            },
            buf.as_mut_ptr(),
        );
        buf
    }
}

/// `CFStringGetCString(s, buf, size, kCFStringEncodingUTF8)`: the bytes, or
/// None if they do not fit in `size` with the NUL.
fn utf8_of(s: CFTypeRef, size: usize) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; size];
    // SAFETY: a CFString and a buffer of `size` bytes.
    let ok = unsafe {
        CFStringGetCString(
            s,
            buf.as_mut_ptr() as *mut _,
            size as CFIndex,
            kCFStringEncodingUTF8,
        )
    };
    if ok == 0 {
        return None;
    }
    let n = buf.iter().position(|&b| b == 0).unwrap_or(size);
    buf.truncate(n);
    Some(buf)
}

fn array_items(a: CFTypeRef) -> Vec<CFTypeRef> {
    if a.is_null() {
        return vec![];
    }
    // SAFETY: a CFArray; its items live as long as it does.
    unsafe {
        (0..CFArrayGetCount(a))
            .map(|i| CFArrayGetValueAtIndex(a, i))
            .collect()
    }
}

fn get(dict: CFTypeRef, key: CFTypeRef) -> CFTypeRef {
    if dict.is_null() {
        return std::ptr::null();
    }
    // SAFETY: a CFDictionary.
    unsafe { CFDictionaryGetValue(dict, key) }
}

/// `findDictionaryInArrayWithIdentifier`.
fn find_with_identifier(array: CFTypeRef, key: CFTypeRef, identifier: i32) -> CFTypeRef {
    for item in array_items(array) {
        let id = get(item, key);
        if !id.is_null() && int_of(id) == Some(identifier) {
            return item;
        }
    }
    std::ptr::null()
}

/// `findDictionaryInArray`: the first item whose `key` equals `name`,
/// ignoring case.
fn find_named(array: CFTypeRef, key: CFTypeRef, name: &[u8]) -> CFTypeRef {
    if array.is_null() {
        return std::ptr::null();
    }
    let Some(item_name) = cfstring(name) else {
        return std::ptr::null();
    };
    for item in array_items(array) {
        let i_name = get(item, key);
        // SAFETY: two CFStrings.
        if !i_name.is_null()
            && unsafe { CFStringCompare(item_name.0, i_name, kCFCompareCaseInsensitive) } == 0
        {
            return item;
        }
    }
    std::ptr::null()
}

/// `findSelectorByName`: the selector identifier (a CFNumber of the font's
/// feature array) of the selector named `name`.
fn find_selector_by_name(feature: CFTypeRef, name: &[u8]) -> CFTypeRef {
    // SAFETY: the keys are Core Text's constants.
    let selectors = get(feature, unsafe { kCTFontFeatureTypeSelectorsKey });
    if selectors.is_null() {
        return std::ptr::null();
    }
    let s = find_named(selectors, unsafe { kCTFontFeatureSelectorNameKey }, name);
    get(s, unsafe { kCTFontFeatureSelectorIdentifierKey })
}

/// `TeXtoPSPoints`.
fn tex_to_ps(pts: f64) -> f64 {
    pts * 72.0 / 72.27
}

/// `PStoTeXPoints`.
fn ps_to_tex(pts: f64) -> f64 {
    pts * 72.27 / 72.0
}

/// `FixedPStoTeXPoints`.
fn fixed_ps_to_tex(pts: f64) -> i32 {
    d2fix(ps_to_tex(pts))
}

/// What `loadAATfont` reads from the feature string, in the order it adds
/// it to the font and the string attributes: enough to make the font again
/// from its file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AatSpec {
    /// `kCTFontFeatureSettingsAttribute`: (feature type, selector) pairs.
    pub settings: Vec<(i32, i32)>,
    /// `tracking=`, as `kCTKernAttributeName`.
    pub tracking: Option<f64>,
    /// `vertical`.
    pub vertical: bool,
    /// `color=` (the font's `FONT_FLAGS_COLORED`), 0xRRGGBBAA.
    pub rgb_value: Option<u32>,
    pub extend: f32,
    pub slant: f32,
    /// `embolden=` already scaled by the size (`embolden * Fix2D(size) / 100`).
    pub embolden: f32,
}

/// The Core Text font of a face of a font file at `scaled_size` (TeX
/// points, 16.16), before `loadAATfont` applies the feature string:
/// `CTFontCreateWithFontDescriptor(descriptor, TeXtoPSPoints(size), NULL)`.
///
/// XeTeX's descriptor comes from Core Text's font manager; here it is the
/// descriptor Core Text makes from the file the font catalog found, the
/// face whose PostScript name is `ps_name` (the `index`th otherwise).
pub struct AatBase {
    font: Cf,
    ct_size: f64,
}

impl AatBase {
    pub fn open(
        path: &[u8],
        index: u32,
        ps_name: Option<&[u8]>,
        scaled_size: i32,
    ) -> Option<AatBase> {
        // SAFETY: Core Foundation calls on objects owned here.
        unsafe {
            let url = Cf::new(CFURLCreateFromFileSystemRepresentation(
                std::ptr::null(),
                path.as_ptr(),
                path.len() as CFIndex,
                0,
            ))?;
            let descs = Cf::new(CTFontManagerCreateFontDescriptorsFromURL(url.0))?;
            let items = array_items(descs.0);
            let by_name = ps_name.and_then(|want| {
                items.iter().copied().find(|&d| {
                    Cf::new(CTFontDescriptorCopyAttribute(d, kCTFontNameAttribute))
                        .and_then(|n| utf8_of(n.0, 1024))
                        .is_some_and(|n| n == want)
                })
            });
            let desc = by_name.or_else(|| items.get(index as usize).copied())?;
            let ct_size = tex_to_ps(fix2d(scaled_size));
            let font = Cf::new(CTFontCreateWithFontDescriptor(
                desc,
                ct_size,
                std::ptr::null(),
            ))?;
            Some(AatBase { font, ct_size })
        }
    }

    /// `CTFontCopyFeatures` of the font, for the feature string's names.
    pub fn features(&self) -> Features {
        // SAFETY: a live font.
        Features(Cf::new(unsafe { CTFontCopyFeatures(self.font.0) }))
    }
}

/// A font's feature array (`CTFontCopyFeatures`), possibly none.
pub struct Features(Option<Cf>);

impl Features {
    fn array(&self) -> CFTypeRef {
        self.0.as_ref().map_or(std::ptr::null(), |c| c.0)
    }

    /// The feature named `name` (ignoring case): its type identifier.
    pub fn find(&self, name: &[u8]) -> Option<FeatureRef<'_>> {
        // SAFETY: Core Text's key.
        let f = find_named(self.array(), unsafe { kCTFontFeatureTypeNameKey }, name);
        (!f.is_null()).then_some(FeatureRef(f, std::marker::PhantomData))
    }
}

/// A feature of a [`Features`] array.
pub struct FeatureRef<'a>(CFTypeRef, std::marker::PhantomData<&'a Features>);

impl FeatureRef<'_> {
    /// `findSelectorByName` and the `CFNumberCompare(selector, zero) >= 0`
    /// test: the (type, selector) setting, or None.
    pub fn setting(&self, name: &[u8]) -> Option<(i32, i32)> {
        let selector = find_selector_by_name(self.0, name);
        if selector.is_null() {
            return None;
        }
        let zero = number_i32(0);
        // SAFETY: two CFNumbers.
        if unsafe { CFNumberCompare(selector, zero.0, std::ptr::null_mut()) } < 0 {
            return None;
        }
        let ty = int_of(get(self.0, unsafe { kCTFontFeatureTypeIdentifierKey }))?;
        Some((ty, int_of(selector)?))
    }
}

/// An AAT font: `loadAATfont`'s string attributes, whose font is the Core
/// Text font of the base font with the features, matrix and cascade list.
pub struct AatFont {
    /// `fontlayoutengine[f]`: a CFDictionary, never changed once made.
    attributes: Cf,
    /// The attributes' `kCTFontAttributeName`.
    font: CFTypeRef,
    /// How it was made: the font file and face the catalog found, the size
    /// (16.16 TeX points) and the options.
    pub path: Vec<u8>,
    pub index: u32,
    pub ps_name: Option<Vec<u8>>,
    pub scaled_size: i32,
    pub spec: AatSpec,
    /// `getFileNameFromCTFont`: the file and face Core Text reads the font
    /// from (the XDV file's font definition names them).
    pub file: Option<(Vec<u8>, u32)>,
    /// `getCachedGlyphBBox`'s cache of [`AatFont::glyph_bbox`].
    bbox_cache: Mutex<HashMap<u16, GlyphBBox>>,
}

// SAFETY: Core Text fonts and the immutable dictionary holding them are
// thread-safe; the dictionary is never changed after `new`.
unsafe impl Send for AatFont {}
unsafe impl Sync for AatFont {}

/// The glyphs `DoAATLayout` gives a word.
pub struct AatLayout {
    pub locations: Vec<(i32, i32)>,
    pub ids: Vec<u16>,
    /// `glyphAdvances` (Core Text's advances, truncated to integers as C's
    /// assignment of a `CGFloat` to a `Fixed` does).
    pub advances: Vec<i32>,
    /// The sum of the runs' widths (16.16 TeX points).
    pub width: i32,
}

impl AatFont {
    /// The rest of `loadAATfont`, after the feature string is read into
    /// `spec`.
    pub fn new(
        base: AatBase,
        path: Vec<u8>,
        index: u32,
        ps_name: Option<Vec<u8>>,
        scaled_size: i32,
        spec: AatSpec,
    ) -> Option<AatFont> {
        // SAFETY: Core Foundation and Core Text calls on objects owned here;
        // every key is a Core Text constant.
        unsafe {
            let key_cb = &kCFTypeDictionaryKeyCallBacks as *const CallBacks;
            let value_cb = &kCFTypeDictionaryValueCallBacks as *const CallBacks;
            let string_attributes = Cf::new(CFDictionaryCreateMutable(
                std::ptr::null(),
                0,
                key_cb,
                value_cb,
            ))?;
            let attributes = Cf::new(CFDictionaryCreateMutable(
                std::ptr::null(),
                0,
                key_cb,
                value_cb,
            ))?;
            if !spec.settings.is_empty() {
                let settings = Cf::new(CFArrayCreateMutable(
                    std::ptr::null(),
                    0,
                    &kCFTypeArrayCallBacks,
                ))?;
                for &(ty, selector) in &spec.settings {
                    let ty = number_i32(ty);
                    let selector = number_i32(selector);
                    let keys = [
                        kCTFontFeatureTypeIdentifierKey,
                        kCTFontFeatureSelectorIdentifierKey,
                    ];
                    let values = [ty.0, selector.0];
                    let setting = Cf::new(CFDictionaryCreate(
                        std::ptr::null(),
                        keys.as_ptr(),
                        values.as_ptr(),
                        2,
                        key_cb,
                        value_cb,
                    ))?;
                    CFArrayAppendValue(settings.0, setting.0);
                }
                CFDictionaryAddValue(attributes.0, kCTFontFeatureSettingsAttribute, settings.0);
            }
            if let Some(tracking) = spec.tracking {
                let n = Cf(CFNumberCreate(
                    std::ptr::null(),
                    kCFNumberDoubleType,
                    &tracking as *const f64 as *const c_void,
                ));
                CFDictionaryAddValue(string_attributes.0, kCTKernAttributeName, n.0);
            }
            if spec.vertical {
                let orientation = number_i32(kCTFontVerticalOrientation as i32);
                CFDictionaryAddValue(attributes.0, kCTFontOrientationAttribute, orientation.0);
                CFDictionaryAddValue(
                    string_attributes.0,
                    kCTVerticalFormsAttributeName,
                    kCFBooleanTrue,
                );
            }
            if let Some(rgb) = spec.rgb_value {
                let red = ((rgb & 0xFF00_0000) >> 24) as f64 / 255.0;
                let green = ((rgb & 0x00FF_0000) >> 16) as f64 / 255.0;
                let blue = ((rgb & 0x0000_FF00) >> 8) as f64 / 255.0;
                let alpha = (rgb & 0x0000_00FF) as f64 / 255.0;
                let color = CGColorCreateGenericRGB(red, green, blue, alpha);
                CFDictionaryAddValue(string_attributes.0, kCTForegroundColorAttributeName, color);
                CGColorRelease(color);
            }
            let mut matrix = CGAffineTransform {
                a: 1.0,
                b: 0.0,
                c: 0.0,
                d: 1.0,
                tx: 0.0,
                ty: 0.0,
            };
            if spec.extend != 1.0 || spec.slant != 0.0 {
                matrix = CGAffineTransform {
                    a: spec.extend as f64,
                    b: 0.0,
                    c: spec.slant as f64,
                    d: 1.0,
                    tx: 0.0,
                    ty: 0.0,
                };
            }
            if spec.embolden != 0.0 {
                let n = Cf(CFNumberCreate(
                    std::ptr::null(),
                    kCFNumberFloatType,
                    &spec.embolden as *const f32 as *const c_void,
                ));
                CFDictionaryAddValue(string_attributes.0, xetex_embolden_key().0, n.0);
            }
            // Disable Core Text font fallback (cascading) with only the last
            // resort font in the cascade list.
            let cascade = Cf::new(CFArrayCreateMutable(
                std::ptr::null(),
                1,
                &kCFTypeArrayCallBacks,
            ))?;
            let last_resort_name = cfstring(b"LastResort")?;
            let last_resort = Cf::new(CTFontDescriptorCreateWithNameAndSize(
                last_resort_name.0,
                0.0,
            ))?;
            CFArrayAppendValue(cascade.0, last_resort.0);
            CFDictionaryAddValue(attributes.0, kCTFontCascadeListAttribute, cascade.0);

            let descriptor = Cf::new(CTFontDescriptorCreateWithAttributes(attributes.0))?;
            let actual = Cf::new(CTFontCreateCopyWithAttributes(
                base.font.0,
                base.ct_size,
                &matrix,
                descriptor.0,
            ))?;
            CFDictionaryAddValue(string_attributes.0, kCTFontAttributeName, actual.0);
            let font = actual.0;
            Some(AatFont {
                attributes: string_attributes,
                font,
                path,
                index,
                ps_name,
                scaled_size,
                spec,
                file: None,
                bbox_cache: Mutex::new(HashMap::new()),
            })
        }
    }

    /// The font's file, for the PDF writer: Core Text's, else the one the
    /// catalog found.
    pub fn file_path(&self) -> Vec<u8> {
        self.file
            .as_ref()
            .map_or_else(|| self.path.clone(), |(p, _)| p.clone())
    }

    /// `aatgetfontmetrics`: ascent, descent, x-height, cap height (Core
    /// Text's, in PostScript points, taken as TeX points as XeTeX does) and
    /// the slant.
    pub fn font_metrics(&self) -> (i32, i32, i32, i32, i32) {
        // SAFETY: a live font.
        unsafe {
            (
                d2fix(CTFontGetAscent(self.font)),
                d2fix(CTFontGetDescent(self.font)),
                d2fix(CTFontGetXHeight(self.font)),
                d2fix(CTFontGetCapHeight(self.font)),
                d2fix((-CTFontGetSlantAngle(self.font) * std::f64::consts::PI / 180.0).tan()),
            )
        }
    }

    /// `getGlyphBBoxFromCTFont`, in TeX points.
    pub fn glyph_bbox(&self, gid: u16) -> GlyphBBox {
        if let Some(b) = self
            .bbox_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&gid)
        {
            return *b;
        }
        // SAFETY: a live font and one glyph.
        let rect = unsafe {
            CTFontGetBoundingRectsForGlyphs(
                self.font,
                kCTFontDefaultOrientation,
                &gid,
                std::ptr::null_mut(),
                1,
            )
        };
        // CGRectIsNull: a null rectangle has an infinite origin.
        let bbox = if rect.origin.x.is_infinite() || rect.origin.y.is_infinite() {
            GlyphBBox::default()
        } else {
            GlyphBBox {
                y_min: ps_to_tex(rect.origin.y) as f32,
                y_max: ps_to_tex(rect.origin.y + rect.size.height) as f32,
                x_min: ps_to_tex(rect.origin.x) as f32,
                x_max: ps_to_tex(rect.origin.x + rect.size.width) as f32,
            }
        };
        self.bbox_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(gid, bbox);
        bbox
    }

    fn advance(&self, gid: u16, orientation: u32) -> f64 {
        let mut adv = CGSize::default();
        // SAFETY: a live font and one glyph.
        unsafe { CTFontGetAdvancesForGlyphs(self.font, orientation, &gid, &mut adv, 1) }
    }

    /// `GetGlyphWidth_AAT`, in TeX points.
    pub fn glyph_width(&self, gid: u16) -> f64 {
        ps_to_tex(self.advance(gid, kCTFontHorizontalOrientation))
    }

    /// `GetGlyphHeightDepth_AAT`.
    pub fn glyph_height_depth(&self, gid: u16) -> (f32, f32) {
        let b = self.glyph_bbox(gid);
        (b.y_max, -b.y_min)
    }

    /// `GetGlyphSidebearings_AAT`.
    pub fn glyph_sidebearings(&self, gid: u16) -> (f32, f32) {
        let advance = self.advance(gid, kCTFontDefaultOrientation);
        let b = self.glyph_bbox(gid);
        (b.x_min, (ps_to_tex(advance) - b.x_max as f64) as f32)
    }

    /// `GetGlyphItalCorr_AAT`.
    pub fn glyph_ital_corr(&self, gid: u16) -> f64 {
        let advance = self.advance(gid, kCTFontDefaultOrientation);
        let b = self.glyph_bbox(gid);
        if b.x_max as f64 > ps_to_tex(advance) {
            b.x_max as f64 - ps_to_tex(advance)
        } else {
            0.0
        }
    }

    /// `MapCharToGlyph_AAT`.
    pub fn map_char_to_glyph(&self, ch: u32) -> i32 {
        let mut glyphs = [0u16; 2];
        let mut txt = [0u16; 2];
        let mut len = 1;
        if ch > 0xFFFF {
            let c = ch - 0x10000;
            txt[0] = (0xD800 + c / 1024) as u16;
            txt[1] = (0xDC00 + c % 1024) as u16;
            len = 2;
        } else {
            txt[0] = ch as u16;
        }
        // SAFETY: a live font, `len` characters and glyph slots.
        if unsafe {
            CTFontGetGlyphsForCharacters(self.font, txt.as_ptr(), glyphs.as_mut_ptr(), len)
        } {
            glyphs[0] as i32
        } else {
            0
        }
    }

    /// `MapGlyphToIndex_AAT`: the glyph named `name`.
    pub fn map_glyph_to_index(&self, name: &[u8]) -> i32 {
        let Some(s) = cfstring(name) else {
            return 0;
        };
        // SAFETY: a live font and a CFString.
        unsafe { CTFontGetGlyphWithName(self.font, s.0) as i32 }
    }

    /// `GetGlyphNameFromCTFont`.
    pub fn glyph_name(&self, gid: u16) -> Vec<u8> {
        // SAFETY: a live font; the graphics font is released here.
        unsafe {
            let cg = CTFontCopyGraphicsFont(self.font, std::ptr::null_mut());
            if cg.is_null() {
                return vec![];
            }
            let mut out = vec![];
            if (gid as usize) < CGFontGetNumberOfGlyphs(cg) {
                if let Some(name) = Cf::new(CGFontCopyGlyphNameForGlyph(cg, gid)) {
                    out = utf8_of(name.0, 256).unwrap_or_default();
                }
            }
            CGFontRelease(cg);
            out
        }
    }

    /// `GetFontCharRange_AAT`.
    pub fn font_char_range(&self, first: bool) -> i32 {
        if first {
            let mut ch = 0;
            while self.map_char_to_glyph(ch as u32) == 0 && ch < 0x10FFFF {
                ch += 1;
            }
            ch
        } else {
            let mut ch = 0x10FFFF;
            while self.map_char_to_glyph(ch as u32) == 0 && ch > 0 {
                ch -= 1;
            }
            ch
        }
    }

    /// `getFileNameFromCTFont`: the font's file (its `kCTFontURLAttribute`)
    /// and face: in a collection, the face whose FreeType PostScript name
    /// is the font's. None where XeTeX gets NULL.
    pub fn file_name(&self, lib: &Arc<FtLibrary>) -> Option<(Vec<u8>, u32)> {
        let face_count = |path: &[u8]| {
            let p = String::from_utf8_lossy(path);
            let src = crate::fontmgr::sfnt::FileBytes::open(std::path::Path::new(&*p)).ok()?;
            crate::fontmgr::sfnt::face_count(&src)
        };
        let ps_name_of =
            |path: &[u8], i: u32| ps_name(&FontInst::new(lib, path, i, 10.0, &mut |_| None)?);
        // SAFETY: a live font; the URL is released here.
        let url = Cf::new(unsafe { CTFontCopyAttribute(self.font, kCTFontURLAttribute) })?;
        let mut buf = vec![0u8; 1024];
        // SAFETY: a CFURL and a buffer of PATH_MAX bytes.
        if unsafe { CFURLGetFileSystemRepresentation(url.0, 1, buf.as_mut_ptr(), 1024) } == 0 {
            return None;
        }
        let n = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        buf.truncate(n);
        let mut index: i64 = 0;
        if let Some(num_faces) = face_count(&buf) {
            if num_faces > 1 {
                // SAFETY: Core Text's key.
                let ps1 = Cf::new(unsafe { CTFontCopyName(self.font, kCTFontPostScriptNameKey) })
                    .and_then(|s| {
                        let len = unsafe { CFStringGetLength(s.0) } as usize;
                        utf8_of(s.0, len * 6 + 1)
                    });
                index = -1;
                for i in 0..num_faces {
                    if let Some(ps2) = ps_name_of(&buf, i) {
                        if ps1.as_deref() == Some(&ps2[..]) {
                            index = i as i64;
                            break;
                        }
                    }
                }
            }
        }
        (index != -1).then_some((buf, index as u32))
    }

    /// The parts of `makefontdef` for an AAT font: vertical, the colour
    /// (`cgColorToRGBA32`), extend and slant (the font's matrix), embolden
    /// and the size (`CTFontGetSize`, PostScript points).
    pub fn font_def_parts(&self) -> (bool, Option<u32>, f32, f32, f32, i32) {
        // SAFETY: the dictionary and font are live; keys are constants.
        unsafe {
            let vertical = !get(self.attributes.0, kCTVerticalFormsAttributeName).is_null();
            let color = get(self.attributes.0, kCTForegroundColorAttributeName);
            let rgba = (!color.is_null()).then(|| {
                let c = CGColorGetComponents(color);
                let comp = |i: usize| ((*c.add(i)) * 255.0 + 0.5) as u8 as u32;
                (comp(0) << 24) | (comp(1) << 16) | (comp(2) << 8) | comp(3)
            });
            let t = CTFontGetMatrix(self.font);
            let mut embolden = 0f32;
            let n = get(self.attributes.0, xetex_embolden_key().0);
            if !n.is_null() {
                CFNumberGetValue(
                    n,
                    kCFNumberFloatType,
                    &mut embolden as *mut f32 as *mut c_void,
                );
            }
            let size = d2fix(CTFontGetSize(self.font));
            (vertical, rgba, t.a as f32, t.c as f32, embolden, size)
        }
    }

    /// `DoAATLayout`: Core Text's layout of `text` with the font's
    /// attributes; `justify_to` (16.16) makes a justified line of that
    /// width (`store_justified_native_glyphs`).
    pub fn layout(&self, text: &[u16], justify_to: Option<i32>) -> AatLayout {
        let mut out = AatLayout {
            locations: vec![],
            ids: vec![],
            advances: vec![],
            width: 0,
        };
        // SAFETY: Core Foundation and Core Text calls on objects owned here
        // or by the line; buffers hold each run's glyph count.
        unsafe {
            let Some(string) = Cf::new(CFStringCreateWithCharacters(
                std::ptr::null(),
                text.as_ptr(),
                text.len() as CFIndex,
            )) else {
                return out;
            };
            let Some(attr_string) = Cf::new(CFAttributedStringCreate(
                std::ptr::null(),
                string.0,
                self.attributes.0,
            )) else {
                return out;
            };
            drop(string);
            let Some(typesetter) = Cf::new(CTTypesetterCreateWithAttributedString(attr_string.0))
            else {
                return out;
            };
            drop(attr_string);
            let Some(mut line) = Cf::new(CTTypesetterCreateLine(
                typesetter.0,
                CFRange {
                    location: 0,
                    length: text.len() as CFIndex,
                },
            )) else {
                return out;
            };
            if let Some(w) = justify_to {
                let line_width = tex_to_ps(fix2d(w));
                // `fract1`: TeX's fraction_one, 2^28 (4096.0 as Fixed).
                let factor = tex_to_ps(fix2d(FRACT1));
                if let Some(justified) =
                    Cf::new(CTLineCreateJustifiedLine(line.0, factor, line_width))
                {
                    line = justified;
                }
            }
            let runs = CTLineGetGlyphRuns(line.0);
            let total = CTLineGetGlyphCount(line.0);
            if total > 0 {
                let mut width = 0i32;
                let font_key = kCTFontAttributeName;
                for run in array_items(runs) {
                    let count = CTRunGetGlyphCount(run);
                    let run_attributes = CTRunGetAttributes(run);
                    let vertical = get(run_attributes, kCTVerticalFormsAttributeName);
                    let all = CFRange {
                        location: 0,
                        length: 0,
                    };
                    let n = count.max(0) as usize;
                    let mut glyphs = vec![0u16; n];
                    let mut positions = vec![CGPoint::default(); n];
                    let mut advances = vec![CGSize::default(); n];
                    let run_width = CTRunGetTypographicBounds(
                        run,
                        all,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                    );
                    CTRunGetGlyphs(run, all, glyphs.as_mut_ptr());
                    CTRunGetPositions(run, all, positions.as_mut_ptr());
                    CTRunGetAdvances(run, all, advances.as_mut_ptr());
                    let run_font = get(run_attributes, font_key);
                    // Core Text substitutes another font for missing glyphs;
                    // XeTeX shows glyph 0 of its own font instead.
                    let same = !run_font.is_null() && CFEqual(self.font, run_font) != 0;
                    for j in 0..n {
                        out.ids.push(if same { glyphs[j] } else { 0 });
                        if vertical == kCFBooleanTrue {
                            out.locations.push((
                                -fixed_ps_to_tex(positions[j].y),
                                fixed_ps_to_tex(positions[j].x),
                            ));
                        } else {
                            out.locations.push((
                                fixed_ps_to_tex(positions[j].x),
                                -fixed_ps_to_tex(positions[j].y),
                            ));
                        }
                        out.advances.push(advances[j].width as i32);
                    }
                    width = width.wrapping_add(fixed_ps_to_tex(run_width));
                }
                out.width = width;
            }
            drop(typesetter);
        }
        out
    }
}

/// `fract1` of XeTeX_mac.c's `CTLineCreateJustifiedLine` call.
const FRACT1: i32 = 0x1000_0000;

/// `kXeTeXEmboldenAttributeName`, `CFSTR("XeTeXEmbolden")`.
fn xetex_embolden_key() -> &'static StaticCf {
    static KEY: std::sync::OnceLock<StaticCf> = std::sync::OnceLock::new();
    KEY.get_or_init(|| {
        let s = cfstring(b"XeTeXEmbolden").expect("an ASCII CFString");
        let r = s.0;
        std::mem::forget(s);
        StaticCf(r)
    })
}

/// A Core Foundation object kept for the life of the process.
struct StaticCf(CFTypeRef);
// SAFETY: an immutable CFString.
unsafe impl Send for StaticCf {}
unsafe impl Sync for StaticCf {}

impl AatFont {
    /// `aatfontget`: `XeTeX_count_glyphs` (1) and `XeTeX_count_features` (8).
    pub fn get(&self, what: i32) -> i32 {
        // SAFETY: a live font.
        unsafe {
            match what {
                1 => CTFontGetGlyphCount(self.font) as i32,
                8 => match Cf::new(CTFontCopyFeatures(self.font)) {
                    Some(list) => CFArrayGetCount(list.0) as i32,
                    None => -1,
                },
                _ => -1,
            }
        }
    }

    fn features(&self) -> Features {
        // SAFETY: a live font.
        Features(Cf::new(unsafe { CTFontCopyFeatures(self.font) }))
    }

    /// `aatfontget1`: `XeTeX_feature_code` (9), `XeTeX_is_exclusive_feature`
    /// (11), `XeTeX_count_selectors` (12).
    pub fn get_1(&self, what: i32, param: i32) -> i32 {
        let mut rval = -1;
        let features = self.features();
        let array = features.array();
        if array.is_null() {
            return rval;
        }
        // SAFETY: the feature array and its dictionaries are live; the keys
        // are Core Text's.
        unsafe {
            match what {
                9 => {
                    if CFArrayGetCount(array) > param as CFIndex {
                        let feature = CFArrayGetValueAtIndex(array, param as CFIndex);
                        if let Some(id) = int_of(get(feature, kCTFontFeatureTypeIdentifierKey)) {
                            rval = id;
                        }
                    }
                }
                11 => {
                    let feature =
                        find_with_identifier(array, kCTFontFeatureTypeIdentifierKey, param);
                    let mut value: CFTypeRef = std::ptr::null();
                    if !feature.is_null()
                        && CFDictionaryGetValueIfPresent(
                            feature,
                            kCTFontFeatureTypeExclusiveKey,
                            &mut value,
                        ) != 0
                    {
                        rval = CFBooleanGetValue(value) as i32;
                    }
                }
                12 => {
                    let feature =
                        find_with_identifier(array, kCTFontFeatureTypeIdentifierKey, param);
                    let selectors = get(feature, kCTFontFeatureTypeSelectorsKey);
                    if !selectors.is_null() {
                        rval = CFArrayGetCount(selectors) as i32;
                    }
                }
                _ => {}
            }
        }
        rval
    }

    /// `aatfontget2`: `XeTeX_selector_code` (13), `XeTeX_is_default_selector`
    /// (15).
    pub fn get_2(&self, what: i32, param1: i32, param2: i32) -> i32 {
        let mut rval = -1;
        let features = self.features();
        // SAFETY: as `get_1`.
        unsafe {
            let feature =
                find_with_identifier(features.array(), kCTFontFeatureTypeIdentifierKey, param1);
            let selectors = get(feature, kCTFontFeatureTypeSelectorsKey);
            if selectors.is_null() {
                return rval;
            }
            match what {
                13 => {
                    if CFArrayGetCount(selectors) > param2 as CFIndex {
                        let selector = CFArrayGetValueAtIndex(selectors, param2 as CFIndex);
                        if let Some(id) = int_of(get(selector, kCTFontFeatureSelectorIdentifierKey))
                        {
                            rval = id;
                        }
                    }
                }
                15 => {
                    let selector = find_with_identifier(
                        selectors,
                        kCTFontFeatureSelectorIdentifierKey,
                        param2,
                    );
                    let mut is_default: CFTypeRef = std::ptr::null();
                    if !selector.is_null()
                        && CFDictionaryGetValueIfPresent(
                            selector,
                            kCTFontFeatureSelectorDefaultKey,
                            &mut is_default,
                        ) != 0
                    {
                        rval = CFBooleanGetValue(is_default) as i32;
                    }
                }
                _ => {}
            }
        }
        rval
    }

    /// `aatfontgetnamed`: `XeTeX_find_feature_by_name` (10) of `name`.
    pub fn get_named(&self, what: i32, name: &[u8]) -> i32 {
        if what != 10 {
            return -1;
        }
        let features = self.features();
        match features.find(name) {
            // SAFETY: Core Text's key.
            Some(f) => int_of(get(f.0, unsafe { kCTFontFeatureTypeIdentifierKey })).unwrap_or(-1),
            None => -1,
        }
    }

    /// `aatfontgetnamed1`: `XeTeX_find_selector_by_name` (14) of `name` in
    /// feature `param`.
    pub fn get_named_1(&self, what: i32, param: i32, name: &[u8]) -> i32 {
        if what != 14 {
            return -1;
        }
        let features = self.features();
        // SAFETY: Core Text's key.
        let feature = find_with_identifier(
            features.array(),
            unsafe { kCTFontFeatureTypeIdentifierKey },
            param,
        );
        if feature.is_null() {
            return -1;
        }
        int_of(find_selector_by_name(feature, name)).unwrap_or(-1)
    }

    /// `aatprintfontname`'s name: `XeTeX_feature_name` (8) or
    /// `XeTeX_selector_name` (9) of XeTeX_ext.h, as UTF-16. xetex.web passes
    /// its own command codes (35 and 36), so TeX Live prints nothing; so
    /// does the port.
    pub fn print_name(&self, what: i32, param1: i32, param2: i32) -> Vec<u16> {
        const FEATURE_NAME: i32 = 8;
        const SELECTOR_NAME: i32 = 9;
        if what != FEATURE_NAME && what != SELECTOR_NAME {
            return vec![];
        }
        let features = self.features();
        // SAFETY: Core Text's keys; the names live as long as the array.
        unsafe {
            let feature =
                find_with_identifier(features.array(), kCTFontFeatureTypeIdentifierKey, param1);
            if feature.is_null() {
                return vec![];
            }
            let name = if what == FEATURE_NAME {
                get(feature, kCTFontFeatureTypeNameKey)
            } else {
                let selectors = get(feature, kCTFontFeatureTypeSelectorsKey);
                let selector =
                    find_with_identifier(selectors, kCTFontFeatureSelectorIdentifierKey, param2);
                get(selector, kCTFontFeatureSelectorNameKey)
            };
            if name.is_null() {
                vec![]
            } else {
                utf16_of(name)
            }
        }
    }
}

// ---- XeTeX_ext.c's `XETEX_MAC` paths ---------------------------------------

use crate::generated::consts::aat_font_flag;
use crate::generated::Globals;
use crate::state::Object;
use std::sync::Arc;

impl Globals {
    /// The AAT font of handle `h`.
    pub(crate) fn aat_engine(&self, h: i32) -> Option<Arc<AatFont>> {
        match self.host.handles.get(h)? {
            Object::Other(o) => o.clone().downcast::<AatFont>().ok(),
            _ => None,
        }
    }

    /// The AAT font of font `f` (`fontarea[f] == AAT_FONT_FLAG`).
    pub(crate) fn aat_font(&self, f: i32) -> Option<Arc<AatFont>> {
        if f < 0 || self.font_area[f as usize] != aat_font_flag {
            return None;
        }
        self.aat_engine(self.font_layout_engine[f as usize])
    }

    /// `fontfeaturewarning(feature, len, setting, len)`.
    fn selector_warning(&mut self, feature: &[u8], setting: &[u8]) {
        let h1 = self
            .host
            .handles
            .alloc(Object::Other(Arc::new(feature.to_vec())));
        let h2 = self
            .host
            .handles
            .alloc(Object::Other(Arc::new(setting.to_vec())));
        self.font_feature_warning(h1, feature.len() as i32, h2, setting.len() as i32);
        self.host.handles.free(h2);
        self.host.handles.free(h1);
    }

    /// `loadAATfont`: the font face `index` of `path` (PostScript name
    /// `ps_name`) at `scaled_size` with the options of `feat`, as a handle;
    /// 0 if Core Text cannot make it.
    pub(crate) fn load_aat_font(
        &mut self,
        path: &[u8],
        index: u32,
        ps_name: Option<Vec<u8>>,
        scaled_size: i32,
        feat: Option<&[u8]>,
    ) -> i32 {
        let Some(base) = AatBase::open(path, index, ps_name.as_deref(), scaled_size) else {
            return 0;
        };
        let mut spec = AatSpec {
            extend: 1.0,
            ..AatSpec::default()
        };
        let mut embolden = 0f32;
        let mut letterspace = 0f32;
        let mut rgb_value = 0u32;
        if let Some(f) = feat {
            let features = base.features();
            let at = |k: usize| f.get(k).copied().unwrap_or(0);
            // interpret features following ":"
            let mut cp1 = 0;
            while at(cp1) != 0 {
                // locate beginning of name=value pair
                if at(cp1) == b':' || at(cp1) == b';' {
                    cp1 += 1;
                }
                while at(cp1) == b' ' || at(cp1) == b'\t' {
                    cp1 += 1;
                }
                if at(cp1) == 0 {
                    break;
                }
                // scan to end of pair
                let mut cp2 = cp1;
                while at(cp2) != 0 && at(cp2) != b';' && at(cp2) != b':' {
                    cp2 += 1;
                }
                // look for the '=' separator
                let mut cp3 = cp1;
                while cp3 < cp2 && at(cp3) != b'=' {
                    cp3 += 1;
                }
                let mut next = false;
                if cp3 != cp2 {
                    // first try for a feature by this name
                    if let Some(feature) = features.find(&f[cp1..cp3]) {
                        let name = &f[cp1..cp3];
                        cp3 += 1;
                        while cp3 < cp2 {
                            while at(cp3) == b' ' || at(cp3) == b'\t' {
                                cp3 += 1;
                            }
                            // a negation `!` is skipped (and not used)
                            if at(cp3) == b'!' {
                                cp3 += 1;
                            }
                            let mut cp4 = cp3;
                            while cp4 < cp2 && at(cp4) != b',' {
                                cp4 += 1;
                            }
                            let setting = &f[cp3.min(cp4)..cp4];
                            match feature.setting(setting) {
                                Some(s) => spec.settings.push(s),
                                None => self.selector_warning(name, setting),
                            }
                            cp3 = cp4 + 1;
                        }
                        next = true;
                    } else {
                        // didn't find feature, try other options...
                        match self.read_common_features(
                            &f[cp1..cp2],
                            &mut spec.extend,
                            &mut spec.slant,
                            &mut embolden,
                            &mut letterspace,
                            &mut rgb_value,
                        ) {
                            1 => next = true,
                            -1 => {}
                            _ => {
                                if f[cp1..].starts_with(b"tracking") && at(cp1 + 8) == b'=' {
                                    let (tracking, _) = super::read_double(f, cp1 + 9);
                                    // (`CFDictionaryAddValue` keeps a key it
                                    // already has: the first `tracking=` holds)
                                    spec.tracking.get_or_insert(tracking);
                                    next = true;
                                }
                            }
                        }
                    }
                }
                if !next {
                    // bad_option: plain "vertical" (with trailing blanks)?
                    if f[cp1..].starts_with(b"vertical") && super::is_plain_vertical(f, cp1, cp2) {
                        spec.vertical = true;
                    } else {
                        self.feature_warning(&f[cp1..cp2]);
                    }
                }
                cp1 = cp2;
            }
        }
        if self.loaded_font_flags & super::FONT_FLAGS_COLORED != 0 {
            spec.rgb_value = Some(rgb_value);
        }
        if embolden != 0.0 {
            spec.embolden = (embolden as f64 * fix2d(scaled_size) / 100.0) as f32;
        }
        if letterspace != 0.0 {
            self.loaded_font_letter_space =
                ((letterspace as f64 / 100.0) * scaled_size as f64) as i32;
        }
        let Some(mut font) = AatFont::new(base, path.to_vec(), index, ps_name, scaled_size, spec)
        else {
            return 0;
        };
        font.file = self.aat_file_name(&font);
        self.native_font_type_flag = aat_font_flag;
        self.host.handles.alloc(Object::Other(Arc::new(font)))
    }

    /// `getFileNameFromCTFont` of an AAT font, with this engine's FreeType.
    pub(crate) fn aat_file_name(&mut self, font: &AatFont) -> Option<(Vec<u8>, u32)> {
        let lib = self.ft_library();
        font.file_name(&lib)
    }
}

/// FreeType's `FT_Get_Postscript_Name` of a font.
pub(crate) fn ps_name(font: &FontInst) -> Option<Vec<u8>> {
    // SAFETY: a live face; the name is a NUL-terminated string FreeType owns.
    unsafe {
        let p = crate::fontlibs::ft::FT_Get_Postscript_Name(font.ft_face);
        (!p.is_null()).then(|| std::ffi::CStr::from_ptr(p).to_bytes().to_vec())
    }
}
