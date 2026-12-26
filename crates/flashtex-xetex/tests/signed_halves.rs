//! web2c's texmfmem.h declares `twohalves`' `B0` and `B1` `short`, not
//! `quarterword`, so TeX Live's xetex reads `type`, `subtype`, `font` and
//! `character` sign-extended (web2rust's `--signed-field`, which
//! web2rust-default.args passes for them); `fourquarters` stays unsigned.
//! TeX Live 2026's xelatex on ctib's ctib4tex.tex (MacTeX, 2026-12-26) shows a
//! character node of code "FE30, left by hyphenation in the LCT font, as
//! `???` in a box dump (`print` of -464); the port showed U+FE30.

use flashtex_xetex::generated::types::{four_quarters, memory_word};

#[test]
fn twohalves_quarters_read_as_c_shorts() {
    let mut w = memory_word::default();
    w.set_hh_b1(0xFE30);
    w.set_hh_b0(0x8000);
    assert_eq!((w.hh_b0(), w.hh_b1()), (-32768, -464));
    assert_eq!((w.hh().b0(), w.hh().b1()), (-32768, -464));
    w.set_hh_b1(0x7FFF);
    assert_eq!(w.hh_b1(), 0x7FFF);
    // the same 16 bits are stored
    assert_eq!(w.to_bits() >> 32, 0x8000_7FFF);
}

#[test]
fn fourquarters_stay_unsigned() {
    let mut q = four_quarters::default();
    q.set_b0(0xFE30);
    q.set_b3(0x8000);
    assert_eq!((q.b0(), q.b3()), (0xFE30, 0x8000));
}
