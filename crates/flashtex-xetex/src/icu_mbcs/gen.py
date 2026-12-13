#!/usr/bin/env python3
"""Tables of ICU's multi-byte converters for icu_mbcs.rs, read from ICU 78 itself.

usage: gen.py ICUCONV OUTDIR

icuconv: cc -I$ICU/include icuconv.c -L$ICU/lib -licuuc -licudata -o icuconv

ICUCONV is icuconv.c built against ICU 78 (TeX Live 2026's xetex links ICU
78.2): it converts each stdin line of hex bytes with ucnv_toAlgorithmic, as
XeTeX_ext.c's input_line does. For every byte sequence the converter's state
table (the <icu:state> lines of its .ucm, repeated in icu_mbcs.rs) makes
complete, the file NAME.bin keeps the code point ICU gives it.

NAME.bin, little-endian: u16 count of blocks; each block is u8 prefix length
(0 to 3), the prefix's bytes, u8 first and last final byte, then a u16 code
point per byte between them (0 where that byte is not final after the
prefix). Sequences through states where everything is unassigned are left
out: icu_mbcs.rs substitutes for them, or for GB 18030's four-byte ones
computes them as ICU does (gb18030Ranges).

The 94-by-94 character sets of ISO-2022 that no converter above holds
(icu_iso2022.rs) are read through the ISO-2022 converters themselves: SET.bin
for each designator and pair of bytes 21..7E, in the same format with the
first byte as the prefix (U+FFFD where ICU gives that).
"""
import subprocess, sys, struct, os

CONVERTERS = {
    'gbk': ('GBK', ['0-80, 81-fe:1, ff', '40-7e, 80-fe']),
    'big5': ('Big5', ['0-80, 81-fe:1, ff', '40-7e, 80-fe']),
    'euckr': ('EUC-KR', ['0-9f, a1-fe:1', 'a1-fe']),
    'win949': ('windows-949', ['0-80, 81-fe:1, ff', '40-7e, 80-fe']),
    'cp949': ('cp949', ['0-84, 8f-fe:1', '40-7e, 80-fe']),
    'sjis': ('Shift_JIS', ['0-80, 81-9f:1, a0-df, e0-fc:1, fd-ff', '40-7e, 80-fc']),
    'eucjp': ('EUC-JP', ['0-8d, 8e:2, 8f:3, 90-9f, a1-fe:1', 'a1-fe', 'a1-e4',
                         'a1-fe:1, a1:4, a3-a4:4, ef-f2:4, f4-fe:4', 'a1-fe.u']),
    'gb18030': ('GB18030', ['0-80, 81:6, 82:7, 83:8, 84:9, 85-fe:3', '81-fe:2', '30-39',
                            '30-39:4, 40-7e, 80-fe', '81-fe:5', '30-39.u',
                            '30:1, 31-34:4, 35:a, 36-39:1, 40-7e, 80-fe',
                            '30-35:1, 36-39:4, 40-7e, 80-fe',
                            '30-35:4, 36:1, 37-39:4, 40-7e, 80-fe',
                            '30-31:1, 32-39:4, 40-7e, 80-fe', '81-fe:5, f4:2']),
}

def parse(lines):
    """Each state: 256 entries, ('t', next) / ('v',) valid / ('u',) unassigned / None illegal."""
    out = []
    for line in lines:
        row = [None] * 256
        for item in line.split(','):
            item = item.strip()
            kind = ('v',)
            if ':' in item:
                item, nxt = item.split(':')
                kind = ('t', int(nxt, 16))
            elif item.endswith('.u'):
                item, kind = item[:-2], ('u',)
            lo, _, hi = item.partition('-')
            for b in range(int(lo, 16), int(hi or lo, 16) + 1):
                row[b] = kind
        out.append(row)
    return out

def main():
    icuconv, outdir = sys.argv[1:3]
    for key, (name, lines) in CONVERTERS.items():
        states = parse(lines)
        seqs = []
        def unassigned(state):
            """Every sequence from `state` on is unassigned (ICU computes
            GB 18030's algorithmically; the others substitute)."""
            return all(e is None or e == ('u',) or (e[0] == 't' and unassigned(e[1]))
                       for e in states[state])
        def walk(state, prefix):
            for b, e in enumerate(states[state]):
                if e is None or e == ('u',):
                    continue
                if e[0] == 't':
                    if not unassigned(e[1]):
                        walk(e[1], prefix + bytes([b]))
                else:
                    seqs.append((prefix, b))
        walk(0, b'')
        inp = ''.join((p + bytes([b])).hex() + '\n' for p, b in seqs)
        res = subprocess.run([icuconv, name], input=inp, capture_output=True, text=True, check=True).stdout.split('\n')
        blocks = {}
        for (p, b), r in zip(seqs, res):
            cps = r.split()
            assert len(cps) == 1, (key, p, b, r)
            cp = int(cps[0], 16)
            assert 0 <= cp <= 0xFFFF, (key, p, b, r)
            blocks.setdefault(p, {})[b] = cp
        data = bytearray(struct.pack('<H', len(blocks)))
        for p in sorted(blocks, key=lambda p: (len(p), p)):
            vals = blocks[p]
            lo, hi = min(vals), max(vals)
            data += bytes([len(p)]) + p + bytes([lo, hi])
            for b in range(lo, hi + 1):
                data += struct.pack('<H', vals.get(b, 0))
        open(os.path.join(outdir, key + '.bin'), 'wb').write(data)
        print(key, len(seqs), len(blocks), len(data))

# 94-sets: converter, bytes before the pair (designator, shift)
SETS94 = {
    'jis0212': ('ISO-2022-JP-1', '1b242844'),
    'gb2312': ('ISO-2022-CN', '1b2429410e'),
    'cns1': ('ISO-2022-CN', '1b2429470e'),
    'cns2': ('ISO-2022-CN', '1b242a481b4e'),
    'isoir165': ('ISO-2022-CN-EXT', '1b2429450e'),
}

def sets94(icuconv, outdir):
    pairs = [(a, b) for a in range(0x21, 0x7f) for b in range(0x21, 0x7f)]
    for key, (name, pre) in SETS94.items():
        inp = ''.join(pre + '%02x%02x\n' % ab for ab in pairs)
        res = subprocess.run([icuconv, name], input=inp, capture_output=True, text=True, check=True).stdout.split('\n')
        rows = {}
        for (a, b), r in zip(pairs, res):
            cps = r.split()
            assert len(cps) == 1, (key, a, b, r)
            cp = int(cps[0], 16)
            assert 0 < cp <= 0xFFFF, (key, a, b, r)
            if cp != 0xFFFD:
                rows.setdefault(a, {})[b] = cp
        data = bytearray(struct.pack('<H', len(rows)))
        for a in sorted(rows):
            vals = rows[a]
            lo, hi = min(vals), max(vals)
            data += bytes([1, a, lo, hi])
            for b in range(lo, hi + 1):
                data += struct.pack('<H', vals.get(b, 0xFFFD))
        open(os.path.join(outdir, key + '.bin'), 'wb').write(data)
        print(key, sum(map(len, rows.values())), len(data))

main()
sets94(*sys.argv[1:3])
