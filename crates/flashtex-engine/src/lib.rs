//! FlashTeX engine core — a Rust translation of TeX Live's `pdftex.web`
//! (pdfTeX 1.40.29, which includes e-TeX).
//!
//! GPL-2.0-or-later (see `LICENSE` in this directory). Per
//! `docs/design/engine-v2/DESIGN.md` §3 nothing MIT-licensed may link this
//! crate; the app talks to it over the `display-list-v3` socket protocol.
//!
//! * `generated/` is produced by `tools/web2rust` from
//!   `third_party/pdftex/pdftex.web` and the change files in `changes/`, and
//!   is committed as-is. Never edit it; change the translator or a change file
//!   and regenerate (see `tools/web2rust/README.md`).
//! * `system.rs` is the hand-written system-dependent layer: Pascal's file
//!   model and the routines web2c's `tex.ch` supplies in C.
//! * `pdftex/` holds pdfTeX's C parts (`utils.c`, `vfpacket.c`, the font and
//!   image writers, ...) behind the interface `changes/ext.ch` declares.
//! * `displaylist/` writes `display-list-v3` (docs/protocol/display-list-v3.md)
//!   at every `\shipout` for the preview, from the page's content stream
//!   and the hooks of `changes/displaylist.ch`; `host/` is the engine host,
//!   which serves it over a Unix socket (binary `flashtex-host`).
//! * `resolver.rs` finds input files: TeX Live's kpathsea (vendored in
//!   third_party/kpathsea, feature `kpathsea`) behind the `FileResolver`
//!   trait; see docs/evidence/file-resolver-2026-09-29/.
//! * `formats.rs` (feature `distribution`) builds and caches formats from
//!   the TeX Live in use, as fmtutil would (DESIGN.md 4.4); `bundle/` is the
//!   content-addressed bundle for machines without TeX Live; see
//!   docs/evidence/distribution-2026-09-29/.
//! * The capacities the generated code was built with are in
//!   `web2rust-default.args` (TeX Live 2026's texmf.cnf values for pdflatex).
//!
//! Feature `tex82` is for the trip test's scratch package only
//! (`scripts/flashtex-trip.sh`), which builds the same system layer against a
//! translation of Knuth's `tex.web` and so leaves out `pdftex/`.

pub mod arena;
#[cfg(not(feature = "tex82"))]
pub mod argcopy;
#[cfg(not(feature = "tex82"))]
pub mod auxread;
#[cfg(all(feature = "bibtex", not(feature = "tex82")))]
pub mod bibtex;
#[cfg(not(feature = "tex82"))]
pub mod boxfrag;
#[cfg(not(feature = "tex82"))]
pub mod boxmemo;
#[cfg(not(feature = "tex82"))]
mod boxpool;
#[cfg(not(feature = "tex82"))]
pub mod capacity;
#[cfg(all(feature = "distribution", not(feature = "tex82")))]
pub use flashtex_runtime::bundle;
#[cfg(not(feature = "tex82"))]
pub mod checkpoint;
pub mod cli;
#[cfg(not(feature = "tex82"))]
pub mod csindex;
#[cfg(not(feature = "tex82"))]
pub mod diag;
#[cfg(not(feature = "tex82"))]
pub mod displaylist;
#[cfg(not(feature = "tex82"))]
pub mod dormant;
#[cfg(not(feature = "tex82"))]
pub mod fmtimage;
#[cfg(feature = "distribution")]
pub use flashtex_runtime::cachetidy;
#[cfg(feature = "distribution")]
pub use flashtex_runtime::formats;
pub use flashtex_runtime::fswatch;
pub use flashtex_runtime::kpseinputs;
mod fontnumbers;
pub mod generated;
pub mod hashcache;
#[cfg(not(feature = "tex82"))]
pub mod host;
#[cfg(not(feature = "tex82"))]
pub mod incr;
#[cfg(not(feature = "tex82"))]
pub mod intrinsics;
#[cfg(not(feature = "tex82"))]
pub mod intrinsics_verify;
#[cfg(not(feature = "tex82"))]
pub mod iso;
#[cfg(not(feature = "tex82"))]
pub mod ix;
#[cfg(unix)]
pub mod latexminted;
#[cfg(not(feature = "tex82"))]
pub mod lazyflush;
#[cfg(not(feature = "tex82"))]
pub mod lineshift;
pub mod lookupproof;
#[cfg(not(feature = "tex82"))]
pub mod macroprof;
#[cfg(all(feature = "makeindex", not(feature = "tex82")))]
pub mod makeglossaries;
#[cfg(all(feature = "makeindex", not(feature = "tex82")))]
pub mod makeindex;
#[cfg(not(feature = "tex82"))]
pub mod marks;
#[cfg(not(feature = "tex82"))]
pub mod midline;
#[cfg(not(feature = "tex82"))]
pub mod objrows;
#[cfg(not(feature = "tex82"))]
pub mod pdftex;
#[cfg(not(feature = "tex82"))]
pub mod profile;
#[cfg(not(feature = "tex82"))]
pub mod readset;
#[cfg(not(feature = "tex82"))]
pub mod regshift;
pub use flashtex_runtime::resolver;
#[cfg(not(feature = "tex82"))]
pub mod revalidate;
pub mod sched;
pub mod shellmemo;
#[cfg(not(feature = "tex82"))]
pub mod stackpeak;
#[cfg(not(feature = "tex82"))]
pub mod statediff;
#[cfg(not(feature = "tex82"))]
pub mod strsearch;
#[cfg(not(feature = "tex82"))]
pub mod synctex;
pub mod system;
#[cfg(not(feature = "tex82"))]
pub mod texlines;

pub use generated::Globals;

// The shared runtime (crates/flashtex-runtime, PLAN.md §3.3 of
// docs/design/xetex), under the paths these modules had here.
#[cfg(all(any(target_os = "linux", target_os = "macos"), not(feature = "tex82")))]
pub use flashtex_runtime::logalloc;
pub use flashtex_runtime::{busy, codec_enum, codec_struct, memstat, os, persist};

/// Measurement builds only (`mem-stats`): every heap allocation counted by
/// tag (`memstat`).
#[cfg(feature = "mem-stats")]
#[global_allocator]
static ALLOC: memstat::Counting = memstat::Counting;
