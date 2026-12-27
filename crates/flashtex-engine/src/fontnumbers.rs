//! Numbers of stretched fonts (changes/font-numbers.ch, BOX-MEMO.md §36).
//!
//! A copy of a font that line breaking stretched is numbered from the top of
//! the range, so that an edit which makes one more or one fewer leaves every
//! other font its number. pdfTeX's own number of font `f` is `font_seq[f]`.

use crate::generated::consts as k;
use crate::generated::globals::Globals;
use std::cell::RefCell;
use std::collections::HashMap;

/// Whether stretched fonts have numbers of their own
/// (`FLASHTEX_FONT_NUMBERS=pdftex`: every font as pdfTeX numbers it).
fn apart() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("FLASHTEX_FONT_NUMBERS").as_deref() != Ok("pdftex"))
}

/// The numbers stretched fonts got on this thread: a copy keeps its own when
/// another is no longer made.
struct Given {
    /// By font and ratio.
    of: HashMap<(i32, i32), i32>,
    /// The next to give.
    next: i32,
}

thread_local! {
    static GIVEN: RefCell<Given> = RefCell::new(Given { of: HashMap::new(), next: k::font_max });
}

impl Globals {
    /// The number to give font `f` stretched by `e` (0: the next ordinary
    /// one). Never in INITEX: a format's fonts are 1, 2, ...
    #[cold]
    #[inline(never)]
    pub fn flashtex_stretched_number(&mut self, f: i32, e: i32) -> i32 {
        if self.ini_version() || !apart() {
            return 0;
        }
        let free = |n: &i32| self.font_seq[*n as usize] == 0;
        // (the lower half is left to the ordinary fonts)
        let below = |n: i32| (k::font_max / 2..=n).rev().find(free);
        GIVEN.with(|g| {
            let mut g = g.borrow_mut();
            // (a state another process stored may have a copy at it)
            if let Some(n) = g.of.get(&(f, e)).copied().filter(free) {
                return n;
            }
            let n = below(g.next).or_else(|| {
                g.of.clear();
                below(k::font_max)
            });
            let Some(n) = n else {
                return 0;
            };
            g.of.insert((f, e), n);
            g.next = n - 1;
            n
        })
    }

    /// The fonts there are, the null font first, as pdfTeX numbers them.
    pub fn fonts_made(&self) -> impl Iterator<Item = i32> + '_ {
        (0..=self.font_ptr).map(|i| self.font_at[i as usize])
    }

    /// The font pdfTeX numbers `n` (0: there is none).
    pub fn font_numbered(&self, n: u32) -> i32 {
        if n <= self.font_ptr as u32 {
            self.font_at[n as usize]
        } else {
            0
        }
    }
}
