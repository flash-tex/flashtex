//! FlashTeX's XeTeX port, phase S0 — a Rust translation of TeX Live 2026's
//! `xetex.web` (XeTeX 0.999998, which includes e-TeX), TFM fonts only.
//!
//! GPL-2.0-or-later (see `LICENSE` in this directory). Per
//! `docs/design/engine-v2/DESIGN.md` §3 nothing MIT-licensed may link this
//! crate. The plan and the phases are `docs/design/xetex/PLAN.md`.
//!
//! * `generated/` is produced by `tools/web2rust` from
//!   `third_party/xetex/xetex.web` and the change files in `changes/`
//!   (`web2rust-default.args`), and is committed as-is. Never edit it.
//! * `system.rs` is the system-dependent layer: Pascal's file model, the
//!   routines web2c's `tex.ch` and `xetex.ch` supply, and XeTeX's Unicode
//!   input files (`XeTeX_ext.c`'s `u_open_in` and `input_line`).
//! * `xetex_ext.rs` holds XeTeX's other C parts behind the interface
//!   `changes/ext.ch` declares: since S1 TECkit font mappings
//!   (`teckit`); native fonts are in `native`; graphics are still stubs.
//! * `state.rs` is the engine's state outside the word space (`Globals::host`,
//!   web2rust's `--host-state`): the handle tables of `changes/ext.ch`, saved
//!   with the word space at a checkpoint, and what TeX Live keeps in C
//!   globals. This crate has no process-wide mutable state; the runtime it
//!   shares with the pdfTeX engine still has some, which moves to per-engine
//!   state in phase S3 (docs/design/xetex/PLAN.md §3.3).
//! * `fontmgr/` is XeTeX's font lookup (`XeTeXFontMgr`, `splitFontName`,
//!   `findnativefont` up to loading), platform-free over
//!   `crates/font-discovery`'s index; `native/` loads what it finds.
//! * `native/` holds native fonts: XeTeX's font loading, shaping and
//!   metrics over TeX Live's HarfBuzz and FreeType (`fontlibs`), native
//!   word nodes and their XDV records.
//! * `out/` is Unicode mode's output (phase S2 part 2): each shipped page
//!   read from the engine's XDV stream into `display-list-v3`, with
//!   dvipdfmx's `\special` language, and the PDF written from it.
//! * The word space (`arena`), the checked array index (`ix`), the command
//!   line, the run's configuration and the file resolver (kpathsea) are the
//!   pdfTeX engine's (`crates/flashtex-engine`), used through its public
//!   interface.

pub use flashtex_engine::arena;
pub use flashtex_engine::ix;
/// TeX Live's HarfBuzz and FreeType (phase S1's native fonts,
/// docs/design/xetex/PLAN.md §3.1): `fontlibs::hb`, `fontlibs::ft`.
pub use flashtex_xetex_fontlibs as fontlibs;
/// TeX Live's TECkit 2.5.13 (font mappings, phase S1): `teckit::TECkit_*`.
pub use flashtex_xetex_teckit as teckit;

pub mod ckpt;
pub mod conv;
pub mod csindex;
pub mod diag;
pub mod dlsource;
pub mod dormant;
pub mod driver;
pub mod fontmgr;
pub mod generated;
#[cfg(unix)]
pub mod host;
pub mod icu_cnv;
pub mod icu_iso2022;
pub mod icu_mbcs;
pub mod intrinsics;
mod intrinsics_verify;
pub mod iso;
pub mod lineshift;
pub mod native;
pub mod out;
pub mod param_tails;
pub mod passreport;
pub mod pic;
pub mod regtrack;
pub mod resident;
pub mod s0file;
pub mod state;
pub mod statediff;
pub mod synctex;
pub mod system;
pub mod ucnv;
mod ucnv_bocu;
mod ucnv_ct;
mod ucnv_data;
mod ucnv_hz;
mod ucnv_isci;
mod ucnv_lmb;
mod ucnv_mbcs;
mod ucnv_scsu;
mod ucnv_u7;
mod undefined;
pub mod xetex_ext;

pub use generated::Globals;
