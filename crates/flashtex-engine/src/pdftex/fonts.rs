//! The state of pdfTeX's font backend, shared by its C files' ports:
//! [`super::mapfile`], [`super::writeenc`], [`super::writefont`],
//! [`super::writet1`], [`super::writet3`] and [`super::tounicode`].
//!
//! In C these are file-level globals and AVL trees. Here they are one
//! struct, taken out of the thread's [`super::CState`] for the length of one
//! call from pdftex.web ([`Globals::with_fonts`]); none of those calls
//! re-enter another. Every AVL tree becomes a `BTreeMap`/`BTreeSet` whose key
//! order is the tree's comparison function (`strcmp` is byte order), so every
//! traversal visits the entries in the C order.

use super::shared::Shared;
use super::with_state;
use crate::generated::Globals;

/// `notdef` (macnames.c): the glyph name of an unused slot. C compares it by
/// pointer; every name equal to `.notdef` is that pointer (the readers never
/// copy one), so comparing the bytes is the same.
pub const NOTDEF: &[u8] = b".notdef";

/// A glyph-name vector (`char **glyph_names`), 256 entries.
pub type GlyphNames = Vec<Vec<u8>>;

/// 256 `notdef`s.
pub fn notdef_names() -> GlyphNames {
    vec![NOTDEF.to_vec(); 256]
}

/// The map is shared inside (`mapfile::State`); the encodings, font
/// descriptors and the glyph-to-Unicode table are [`Shared`] whole: they
/// change when a font is first used or written, not on every page.
#[derive(Default, Clone)]
pub struct Fonts {
    pub map: super::mapfile::State,
    pub enc: Shared<super::writeenc::State>,
    pub wf: Shared<super::writefont::State>,
    pub tu: Shared<super::tounicode::State>,
}

// Checkpoint registration (crate::checkpoint): the state is cloned at a
// checkpoint and persisted with a snapshot.
crate::codec_struct!(Fonts { map, enc, wf, tu });

thread_local! {
    /// What stands in for the font state in [`super::CState`] while
    /// [`Globals::with_fonts`] has it out. `std::mem::take` made a fresh
    /// `Fonts::default()` (three `Arc` allocations) and dropped it again on
    /// every call, and `isscalable` runs once per character shipped out
    /// (`adv_char_width`): 20% of plain-1000's CPU
    /// (docs/evidence/l6-optimizations-2026-09-29/). The stand-in is made
    /// once per thread and swapped in and out; nothing reads it (the backend
    /// is not re-entered, and no checkpoint is taken inside a call).
    static SPARE: std::cell::Cell<Option<Fonts>> = const { std::cell::Cell::new(None) };
}

impl Globals {
    /// Run `f` with the font backend's state.
    ///
    /// The state goes back also when `f` unwinds: a fatal error inside the
    /// backend (`pdftex_fail`, e.g. `fwrite() failed` while a font is
    /// written) ends the run by unwinding to the resident host
    /// (`system::exit_process`, `EngineExit`), and the run's state as it
    /// stopped is what a restore keeps of the old run (its `capture_ext`).
    /// Left out, the backend stayed out: that capture asserted ("checkpoint
    /// while the font backend is out") and the host's next compile failed.
    pub fn with_fonts<R>(&mut self, f: impl FnOnce(&mut Globals, &mut Fonts) -> R) -> R {
        /// Puts the font state back into `CState` when dropped (an `Option`,
        /// so that no `Fonts::default()` is made: `SPARE`).
        struct Out(Option<Fonts>);
        impl Drop for Out {
            fn drop(&mut self) {
                if let Some(mut st) = self.0.take() {
                    with_state(|s| {
                        std::mem::swap(&mut s.fonts, &mut st);
                        s.fonts_busy = false;
                    });
                    SPARE.with(|c| c.set(Some(st)));
                }
            }
        }
        let mut st = SPARE.with(|c| c.take()).unwrap_or_default();
        with_state(|s| {
            assert!(!s.fonts_busy, "pdfTeX's font backend was re-entered");
            s.fonts_busy = true;
            std::mem::swap(&mut s.fonts, &mut st);
        });
        let mut out = Out(Some(st));
        f(self, out.0.as_mut().unwrap())
    }

    /// `makecstring(s)`: the bytes of string `s` up to its first NUL.
    pub fn c_string(&self, s: i32) -> Vec<u8> {
        let mut b = self.str_bytes(s);
        if let Some(i) = b.iter().position(|&c| c == 0) {
            b.truncate(i);
        }
        b
    }

    /// `getnullstr()`: the number of the empty string `""` of the string
    /// pool, the initial `\pdffontattr` of every font.
    pub fn null_str(&self) -> i32 {
        let mut s = 256;
        while s < self.str_ptr {
            if self.str_start[s as usize + 1] == self.str_start[s as usize] {
                return s;
            }
            s += 1;
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::super::{shared::Shared, snapshot_state, with_state};
    use crate::generated::Globals;

    /// A run that ends inside the font backend (`pdftex_fail` unwinds to
    /// the resident host) leaves the backend's own state in `CState`, not
    /// the stand-in, and a checkpoint can be taken after it.
    #[test]
    fn an_unwind_out_of_the_font_backend_puts_it_back() {
        let mut g = Globals::new();
        let enc = with_state(|s| s.fonts.enc.clone());
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            g.with_fonts(|_, _| -> () {
                std::panic::resume_unwind(Box::new(crate::system::EngineExit(1)))
            })
        }));
        assert!(r.is_err());
        assert!(
            !with_state(|s| s.fonts_busy),
            "the font backend is still out"
        );
        assert!(
            with_state(|s| Shared::ptr_eq(&s.fonts.enc, &enc)),
            "the font state is the stand-in"
        );
        assert!(snapshot_state().is_ok());
        g.with_fonts(|_, _| ());
    }
}
