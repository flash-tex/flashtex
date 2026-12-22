# Auxiliary-tool fixtures

Small but real documents that need a tool after pdflatex, for
`xtools.py parity` against `latexmk -pdf` (TeX Live 2026). Each is
`<dir> main.tex`:

| fixture | what it needs | latexmk runs |
|---|---|---|
| `natbib-paper` | natbib + `plainnat` | bibtex |
| `biblatex-paper` | biblatex, `authoryear` | biber |
| `makeindex-book` | `makeidx`, subentries, `see`, ranges, `@` sort keys | makeindex |
| `imakeidx-multi` | two indexes with imakeidx (it also runs makeindex itself through restricted `\write18`) | makeindex ×2 |
| `xindy-index` | `imakeidx[xindy]`: texindy is not in `shell_escape_commands`, so latexmk's makeindex makes the `.ind` | makeindex |
| `glossaries-thesis` | report with `\include`d chapters, glossaries (main + acronyms), an index and natbib; ships latexmk's `glossaries_latexmkrc` | makeglossaries, makeindex, bibtex |
| `glossaries-automake` | glossaries `automake` (makeindex through restricted `\write18`) | pdflatex only |
| `nomencl-paper` | nomencl; ships latexmk's `nomenclature_latexmkrc` | makeindex on `.nlo` |
| `multibib-paper` | multibib, three bibliographies | bibtex ×3 |
| `bibunits-paper` | bibunits, two units | bibtex ×2 |
| `minted-paper` | minted 3 (`latexminted` is in `shell_escape_commands`) | pdflatex only |
| `pythontex-paper` | pythontex: neither latexmk nor FlashTeX runs the pythontex program, so both print `??` | pdflatex only |

The `latexmkrc` files are latexmk's own examples
(`texmf-dist/doc/support/latexmk/example_rcfiles`), as a project ships them;
latexmk reads them from the document's directory, and the FlashTeX hosts
apply the same rules built in (`crates/flashtex-engine/src/host/external.rs`).

    printf '%s main.tex\n' "$PWD"/tools/external-tools/fixtures/*/ > /tmp/list
    python3 tools/external-tools/xtools.py parity --host target/release/flashtex-host \
        --formats FMTDIR --pool crates/flashtex-engine/pdftex.pool --list /tmp/list

On macOS 26, TeX Live 2026's own `biber` cannot start (its loader calls
`lipo -extract_family`, which macOS 26's lipo lacks). For the oracle, pass
`--texbin` a directory of links to `/Library/TeX/texbin` whose `biber` is
the arm64 slice (`lipo biber -thin arm64 -output DIR/biber`).
