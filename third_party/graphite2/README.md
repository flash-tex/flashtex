# `third_party/graphite2`

TeX Live 2026's own Graphite2, **unmodified**, for the Unicode mode's
Graphite fonts (`docs/design/xetex/PLAN.md` §3.1, phase S2). TeX Live builds
HarfBuzz with Graphite2 (`HAVE_GRAPHITE2`), so a font loaded with `/GR`
(fontspec's `Renderer=Graphite`) is shaped by HarfBuzz's `graphite2` shaper,
and XeTeX answers `\XeTeXcountfeatures`, `\XeTeXfeaturename` and the other
Graphite queries from the font's `Feat` table through it
(`XeTeXLayoutInterface.cpp`). FlashTeX uses the Graphite2 TeX Live 2026's
`xetex` is built with. Built by `crates/flashtex-xetex/fontlibs`
(`flashtex-xetex-fontlibs`), with HarfBuzz.

## Pin

| | |
|---|---|
| Upstream | TeX Live source tree, GitHub mirror <https://github.com/TeX-Live/texlive-source> |
| Tag | `tags/texlive-2026.1` ("texlive-2026.1 tag based on r78399") |
| Commit | `6a300188053b8f2ded89dbd52293732a706b9c0e` (the same pin as `third_party/harfbuzz`, `third_party/teckit`, `third_party/xetex`) |
| Path | `libs/graphite2/graphite2-src/`, `libs/graphite2/TLpatches/`, `libs/graphite2/version.ac`, `libs/graphite2/ChangeLog` |
| Version | 1.3.14 (`libs/graphite2/version.ac`; TeX Live imported <http://sourceforge.net/projects/silgraphite/files/graphite2/> on 2020-04-10, `libs/graphite2/TLpatches/ChangeLog`) |
| Fetched | 2026-12-25 |

Every file's Git blob id equals the one in TeX Live's tree at that commit.
`crates/flashtex-xetex/tests/pinned_libs.rs` fails if the linked library's
`gr_engine_version()` is not 1.3.14, if this table says another, or if any
file differs from `SHA256SUMS` or is missing from it.

TeX Live's changes to the upstream release (`TLpatches/TL-Changes`) are
removals only: `setup.py` and the `contrib`, `debian-src`, `doc`,
`gr2fonttest`, `python` and `tests` directories. No source file is patched.

## Files

`graphite2-src/` is TeX Live's whole tree (81 files): the sources and headers
`libgraphite2.a` compiles, plus the CMake files, `json.cpp` (tracing, not
compiled) and `call_machine.cpp` (the virtual machine for compilers without
computed `goto`). `TLpatches/`, `version.ac` and `ChangeLog` are TeX Live's,
for reference. Checksums of every file are in `SHA256SUMS`:

```sh
cd third_party/graphite2 && shasum -a 256 -c SHA256SUMS
```

## Build

As `libs/graphite2/Makefile.am` and `configure.ac`: the 27 sources of
`libgraphite2_a_SOURCES`, `direct_machine.cpp` (`DIRECT_TYPE`, set when the
compiler is GCC or clang) and `FileFace.cpp` (`WITH_FILEFACE`, always on),
with `-I src -I include -DGRAPHITE2_STATIC -DGRAPHITE2_NSEGCACHE
-DGRAPHITE2_NTRACING`. TeX Live also passes
`-DGRAPHITE2_CUSTOM_HEADER='<config.h>'`, which no source of 1.3.14 reads.
HarfBuzz is compiled with `-I include -DGRAPHITE2_STATIC`
(`m4/kpse-graphite2-flags.m4`) and `HAVE_GRAPHITE2` in its `config.h`.

## What XeTeX uses

The feature queries (`gr_face_n_fref`, `gr_fref_label` and the rest, on the
`gr_face` HarfBuzz made for the font), the shaping through HarfBuzz, and the
version in `xetex --version`. XeTeX's Graphite line breaking
(`\XeTeXlinebreaklocale "G"`, `initGraphiteBreaking`) needs
`hb_graphite2_font_get_gr_font`, which HarfBuzz 12.3.2 always answers with
NULL, so TeX Live 2026's `xetex` breaks such text with ICU like any other
locale, and so does FlashTeX.

## Licence

Graphite2 (`graphite2-src/COPYING`) may be used under the GNU LGPL 2.1 or
later, the Mozilla Public License, or the GNU GPL 2 or later. FlashTeX's
Unicode-mode engine is GPL-2.0-or-later and uses Graphite2 under the GPL 2 or
later.
