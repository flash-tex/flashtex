# The no-TeX-Live bundle

FlashTeX's new engine reads the user's TeX Live when there is one. Without it, it reads a
**bundle**: a content-addressed archive of TeX Live files, fetched by byte range on first use
and pinned by its SHA-256 digest (DESIGN.md §4.4, D12; Tectonic's model). This page says what
the bundle is, how it is made and published, and under which terms its files are distributed.

## Distribution notice

**The bundle carries unmodified TeX Live packages under their own licences.** Every file in it
is a file of TeX Live 2026, byte for byte, belonging to a TeX Live package that the bundle
carries *whole* (all of that package's runfiles, its licence statement among them). Most are
under the LaTeX Project Public Licence; the others are under the free licences TeX Live
records for them (GPL, OFL, public domain, Knuth's, and so on). Each release lists every
package with its licence (`packages.tsv`, from TeX Live's package database) and attaches TeX
Live's own `LICENSE.TL` and `LICENSE.CTAN`.

- FlashTeX's licences (MIT for the app, GPL-2.0-or-later for the engine) do not cover these
  files, and the bundle does not change their terms.
- Nothing is patched, so LPPL clause 6 (distributing a modified work) never applies
  (DESIGN.md §3, §4.4).
- **Sources and documentation** are TeX Live's: each package's `<package>.source.tar.xz` and
  `<package>.doc.tar.xz` on TeX Live's network (`https://mirrors.ctan.org/systems/texlive/tlnet/archive/`;
  after TeX Live 2026 is frozen, `https://ftp.math.utah.edu/pub/tex/historic/systems/texlive/2026/`),
  TeX Live's Subversion repository (`https://tug.org/svn/texlive/`, at the revisions
  `packages.tsv` gives, with each container's SHA-512) and CTAN (`https://ctan.org/pkg/<name>`).
- **Only free licences.** `texbundle.py pack` and `notes` refuse any package whose recorded
  licence is `nosell`, `nodistrib`, `noinfo`, `nonfree`, `other-nonfree`, `nosource`,
  `shareware`, `unknown` or non-commercial
  (`cc-by-nc*`), and any package with no licence recorded unless it is allowed by name, with
  the reason, in `NO_LICENCE_RECORDED` (today `hyphen-*` and `latexconfig`).
- **GPL source.** GPL-licensed packages with a TeX Live source container are pointed to; for
  the rest, whose bundled files are the form TeX Live distributes for modification (TeX macro
  files, metrics, Type 1 fonts), the release notes carry a written offer of the complete
  corresponding source, valid for at least three years.
- The app ships only the lock (a URL and a digest). Nothing is downloaded until the user agrees
  in the Download TeX Files sheet (`apps/mac/Sources/FlashTeXMac/EngineV3Bundle.swift`).

## What is in it

- `tools/bundle/tl2026/packages.txt`: the packages carried whole, every one that owns a file the
  parity fixtures, the arXiv corpus (`arxiv-2025-01`), the beamer corpus and `packages-2026`
  read (`texbundle.py record` + `derive`: the engine's read sets over the bundle's tree, and
  MacTeX's `pdflatex -recorder`).
- `tools/bundle/tl2026/extra.txt` (since `texbundle-tl2026-2`): hand-picked packages no
  recording of the engine can find, packed besides `packages.txt`: what the tools the engine
  host runs in-process read (bibtex's standard styles and `xampl.bib`, makeindex's styles;
  lane RUST-TOOLS) and common bibliography and index styles the corpora do not use (urlbst,
  apacite, chicago, harvard, biblatex-ieee, biblatex-apa, biblatex-ext, nomencl). Each line
  says why; the packer's licence check covers them. Since `texbundle-tl2026-3`, also what
  Unicode mode (`flashtex-host-unicode`) reads, derived from that engine's read sets over the
  XeTeX cases and fontspec, unicode-math, polyglossia and xeCJK documents: xelatex.ini
  (tex-ini-files), the UTF-8 hyphenation patterns of every language (the hyphen-* packages),
  fontspec, unicode-math, l3backend's xetex driver, unicode-data, TECkit's tex-text.tec
  (xetex), Latin Modern Math (lm-math), STIX Two, Libertinus, TeX Gyre Math, polyglossia,
  xeCJK with ctex's hook and the Fandol fonts. `scripts/notex-host-check.sh --host-unicode`
  checks that the Unicode host builds xelatex.fmt and compiles from the bundle alone.
  Since `texbundle-tl2026-4`, what the Unicode corpus (`tools/xetex-corpus`, 39 typical
  xelatex documents built with no TeX Live) read and the bundle lacked: bidi (polyglossia's
  right-to-left languages), zhnumber (ctex), xltxtra with xunicode and realscripts, and the
  OpenType fonts documents name by file: CM Unicode, XITS, Fira Math, Amiri and Culmus.
  Also what the M3 Unicode corpus (`tools/unicode-m3/corpus.json`) read beyond those, found
  by `tools/unicode-m3/bundle_gaps.py` (unicode-m3-bundle.yml): thuthesis with bibunits and
  notoccite, l3experimental (l3draw), showexpl, typogrid, Harano Aji, UnBatang
  (unfonts-core), New Computer Modern, DejaVu and GFS Complutum.
- Since `texbundle-tl2026-4`, one file of FlashTeX's own besides TeX Live's:
  `texmf-var/fonts/misc/flashtex/flashtex-xetex-fonts.json`, the names of the bundle's
  OpenType and TrueType faces, written at pack time (`--font-index-tool`) so that Unicode
  mode finds them by name with no TeX Live (`docs/design/xetex/PLAN.md` §3.4, #1783).
- `tools/bundle/tl2026/core.txt`: the core range, first in the file, what building
  `pdflatex.fmt` and a hello-world read (`texbundle.py core`), so a first compile needs one
  request for it.
- Never: installed formats (the engine builds its own), the installation's own `texmf.cnf`,
  `tlpkg/`, binaries (`bundle/build.rs`).

The tree is the official `texlive/texlive` image (scheme-full, TeX Live 2026; LaTeX
2026-11-01, patch level 0, expl3 2026-11-26; the image of 2026-12-06) pinned by digest in
`bundle-publish.yml` (owner decision, 2026-10-04; re-pinned for LaTeX 2026-11-01 on
2026-12-12, before which it was the image of 2026-10-04 with LaTeX 2026-06-01), laid out by `tools/bundle/fetch_image.py`, which verifies every byte against that
digest, refuses any member, symlink or hard link that would leave the tree, and needs no
container runtime. The parity job's scheme-medium image lacks 258 of the 464 packages, 35 of
them fonts whose maps updmap must merge; adding them from TeX Live's network pinned by archive
hash would break whenever one is updated.

**Who updates the image, and the mirror.** The Commander updates `BUNDLE_IMAGE` by hand, about
twice a year with the LaTeX releases (DESIGN.md §7), and publishes a new
`texbundle-tl2026-<n>`. Docker Hub keeps a digest downloadable only while it chooses to, and a
digest no tag points at any more may go. So the publish job first copies the image to
`ghcr.io/flash-tex/texlive` with `skopeo copy --all --preserve-digests` (the same digests,
checked) and `fetch_image.py --mirror ghcr.io/flash-tex/texlive` falls back to it. The GHCR
package is created private on the first publish and is then made **public** (package settings;
Commander ruling, 2026-10-04), so anyone can rebuild the bundle. After the last layer,
`fetch_image.py` also walks the tree and refuses any symlink that resolves outside it, since a
later link can redirect one checked earlier.

**Byte-identical anywhere.** The bundle's digest is the SHA-256 of its file list (paths and
contents); the file itself is also the same bytes on a Mac and on Linux, since every gzip
member's header carries the same OS byte (`bundle/gz.rs`). Measured: the Mac and the CI runner
both pack `9f434472…` into a file with SHA-256 `9cad321c…`.

## Publishing (GitHub Release assets)

Release asset downloads redirect to a CDN that answers `Range` requests with 206 (measured
2026-10-04), which the fetcher (`bundle/fetch.rs`, through `curl -L`) needs.

1. Change `packages.txt`, `core.txt`, the image pin or the packer, and dispatch
   **bundle publish** without `publish`: a dry run. It packs twice (byte-identical), checks
   `core.txt` against the engine's recording over the tree, makes the oracle references and
   the notes, and runs **notex gate** on the packed bundle. Its summary gives the digest.
2. Write the new tag (`texbundle-tl2026-<n+1>`) and that digest into
   `tools/bundle/tl2026/flashtex-bundle.lock`, review, merge.
3. Dispatch **bundle publish** with `publish`, **from main** (any other ref fails). The publish
   job waits for a required reviewer (the owner) on the `texbundle-release` environment, which
   only main may deploy to. It mirrors the image (above), refuses a digest other than the
   lock's and a tag that exists (a published bundle is never replaced), creates the release
   (`--latest=false`, so the app's releases stay "latest") and checks that the lock's URL
   serves byte ranges of the packed file.
4. Dispatch **notex gate**: it compiles the gate documents on a Mac without TeX Live from the
   published bundle over HTTPS, against the release's `oracle-refs.json`.

`apps/mac/scripts/make-app.sh` copies the lock into `Contents/Resources/engine/`.

## biber, fetched on demand (#1782)

biblatex's default backend, biber, is a Perl program TeX Live ships as one executable per
platform; FlashTeX runs bibtex and makeindex itself but not biber. With no TeX Live,
`bundle publish` mirrors TeX Live 2026's biber as a **separate release** (`tl2026/biber.txt`
names its tag, version and the SHA-512 of each TeX Live container; `tools/bundle/biber.py`
checks them and that the bundle's tree has the same biber version, so it agrees with
biblatex): per platform (`universal-darwin`, `x86_64-linux`, `aarch64-linux`, `windows`) the
executable, unmodified, gzipped; the source container; and a notice (Artistic License 2.0). The
lock pins each asset (`biber_url_<arch>`, `biber_sha256_<arch>`, `biber_size_<arch>`, with `_` for `-` in
`<arch>`: the lines the pack job prints). The first time a document needs biber (its run wrote a `.bcf`)
the host skips it with "FlashTeX will download biber (~70 MB) to build this bibliography";
the app asks, and a yes restarts the host with `FLASHTEX_BIBER_ALLOW_FETCH=<sha256>@<url>`
for exactly the pinned asset. The host (`bundle::biber::ensure`, both hosts) then fetches it,
checks its SHA-256, keeps it in the bundle cache under that digest, and runs it as it runs
TeX Live's biber: a child process, with external tools on (a trusted project). Publishing the
biber release is the owner's step, with the bundle's.

## The gate

`texbundle.py gate` (in `notex-gate.yml`, GitHub-hosted macOS, no TeX Live; the engine under
`sandbox-exec` denying every TeX Live location, as `crates/flashtex-engine/tests/bundle_notex.rs`) compiles every
parity fixture and a 30-paper arXiv sample (`tl2026/gate.json`) from the bundle alone and
requires each PDF to be byte-identical to TeX Live's pdflatex's in the bundle's tree
(`oracle-refs.json`: hashes only; no third-party PDF is published). `tl2026/gaps.json` lists
the known gaps: fonts METAFONT makes at run time and EPS figures converted through
`\write18`, until those lanes land.

The same job then runs `scripts/notex-host-check.sh`, the app's own path: `flashtex-host`
configured as the app configures it (`FLASHTEX_BUNDLE_LOCK` and the user's consent as
`FLASHTEX_BUNDLE_ALLOW_FETCH=<digest>@<url>`, `EngineV3Bundle.swift`), compiling over its socket
(`dl3-client`) the app's blank template, an article with amsmath, graphicx and hyperref, and a
beamer deck, cold and then warm. The host must report no TeX Live, the bundle's resolver and a
ready `pdflatex` format. On a Mac with TeX Live it hides it with `sandbox-exec`, so it also runs
locally:

    cargo build --release -p flashtex-engine --bin flashtex-host -p flashtex-display-list --bin dl3-client
    scripts/notex-host-check.sh --host target/release/flashtex-host \
        --client target/release/dl3-client --out /tmp/notex-host

It checks that the path works; byte identity is the gate's job.
