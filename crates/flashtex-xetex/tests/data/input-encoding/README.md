# `\XeTeXinputencoding` with ICU converters (issue #2382)

Each directory is one case of `tests/input_encoding_icu.rs`: `p.tex` (and
the files it reads), and `p.log` and `p.xdv` as TeX Live 2026's xetex made
them (MacTeX 2026, macOS arm64, ICU 78.2; 2026-11-15):

```sh
SOURCE_DATE_EPOCH=0 FORCE_SOURCE_DATE=1 xetex -ini -etex -no-pdf -interaction=nonstopmode p.tex
```

The test runs the port the same way and compares the log from its `**`
line on (TeX Live names the file `./p.tex`, the port's `cwd` resolver
`p.tex`), and the XDV file byte for byte.

- `sbcs`, `unicode`: for each converter name, `\XeTeXdefaultencoding` names
  it, `\openin` opens a data file `dN.dat` and `\readline` reads its lines
  (`input_line`'s `ICUMAPPING` branch); the log shows each line as read and
  its character codes. `sbcs` reads the bytes 00–FF (but LF and CR) through
  single-byte tables (with `swaplfnl`, ICU's name matching, and names ICU
  does not open); `unicode` reads ill-formed and BOM-led lines through the
  UTF-8, CESU-8, US-ASCII, UTF-16 and UTF-32 converters; `mbcs` reads
  random lines, lead and trail byte sweeps, GB 18030 four-byte forms, SI/SO
  sequences and truncated sequences through multi-byte tables (GB 18030,
  EBCDIC SI/SO `ibm-1390` and its DBCS-only `ibm-16684`, the DBCS-only
  `ibm-971`, `gsm-03.38` with its extension table, extension-only tables,
  EUC-TW), and CJK text (encoded by Python's codecs) through `Shift_JIS`,
  `EUC-JP`, `GBK`, `GB18030`, `Big5`, `EUC-KR` and others.
- The others switch `\XeTeXinputencoding` in the document itself: a UTF-16
  name over ASCII text (`! Emergency stop`, as TeX Live), text really in
  UTF-16 or UTF-32 (each line then ends in U+FFFD, the LF's other byte),
  CESU-8, ill-formed UTF-8, cp1252, CR line ends, and
  `\XeTeXdefaultencoding` for an `\input` file.
- `utf7-imap` (made with TeX Live 2026's xetex on Linux x86_64, ICU 78.2,
  2026-12-23): ICU's algorithmic UTF-7 and IMAP-mailbox-name converters
  through `\XeTeXdefaultencoding` (well-formed base64 runs, `+-` and
  `&-`, illegal bytes, left-over bits, truncated runs, surrogates, a name
  ending in Unicode mode, aliases, `version=1` and a `version=2` that ICU
  refuses), then a document line in UTF-7 that switches with
  `\XeTeXinputencoding` and ends the run in UTF-7 (`+AFw-end`).
- `hz` (made with TeX Live 2026's xetex on Linux x86_64, ICU 78.2,
  2026-12-23): ICU's HZ converter (and its alias `HZ-GB-2312`) through
  `\XeTeXdefaultencoding`: `~~`, `~{`/`~}` segments with GB 2312 pairs
  read through GBK (user-defined rows included), empty segments, bad
  escapes, lead and trail bytes out of range, a lead byte or `~` left at a
  line's end, then a document line in HZ.
- `scsu`, `bocu1`, `iscii`, `lmbcs` (made with TeX Live 2026's xetex on
  macOS arm64, MacTeX 2026, ICU 78.2, 2026-12-26): ICU's algorithmic SCSU,
  BOCU-1, ISCII and LMBCS converters through `\XeTeXdefaultencoding`,
  over hand-made edge cases (SCSU windows, quotes, reserved window
  offsets and Unicode mode; BOCU-1 text in many scripts, resets, bad trail
  bytes, differences out of range and truncated sequences; ISCII script
  switches with ATR, EXT, INV, nukta and halant contexts, double danda
  and Gurmukhi clusters, every version 0..8 and a version 9 that ICU
  refuses; LMBCS group bytes, the exceptions table, the Unicode group,
  doubled group bytes and every optimization group) and 150 to 200
  random lines each, then a document line in the encoding. Each `p.tex`
  writes an empty line first (`\immediate\write17{}`), so that TeX
  Live's `(./p.tex` and the port's `(p.tex` do not move a log line break.
- `ctext` (made the same way, 2026-12-26): ICU's x11-compound-text
  converter through `\XeTeXdefaultencoding`: every escape sequence and its
  table, truncated and unknown escapes, sequences cut by an escape (which
  the converter hands to the table on its own state), the state carried
  from line to line (`_CompoundTextReset` keeps it), and 250 random lines;
  then document lines that switch to Latin-2 and stay there on the next
  line.
