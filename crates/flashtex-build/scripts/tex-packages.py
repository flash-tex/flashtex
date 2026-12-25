#!/usr/bin/env python3
"""Writes ../src/missing/packages.txt: which TeX Live package has which file.

    python3 crates/flashtex-build/scripts/tex-packages.py TLPDB CONTENTS [--check]

TLPDB: `tlpkg/texlive.tlpdb` of a full TeX Live (every scheme's packages).
CONTENTS: Debian's or Ubuntu's `Contents-amd64.gz` (or `Contents-all.gz`), for
the names of its packages. Both only name files; nothing of the packages is in
the table.

The table's lines:

    @collection-latexextra texlive-latex-extra       a collection, Debian's name for it
    siunitx 23 .sty siunitx-v2.sty                   a package, its collection (by its place
                                                     above), its files (`.sty`: siunitx.sty)
    lmodern 5=lmodern .sty                           ... that Debian has elsewhere
    ~cmr10 cm                                        fonts' metrics: from this name on (in
                                                     order), up to the next, they are cm's
"""
import collections, gzip, re, sys
from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / "src/missing/packages.txt"
KINDS = {"sty", "cls", "clo", "def", "ldf", "cfg", "code.tex", "bst", "bbx", "cbx", "lbx", "ist", "otf", "ttf"}


def tlpdb(path):
    packages, now, runs = {}, None, False
    for line in open(path, encoding="utf-8", errors="replace"):
        line = line.rstrip("\n")
        if line.startswith("name "):
            now = packages[line[5:]] = {"files": [], "depend": []}
        elif line.startswith("depend "):
            now["depend"].append(line[7:])
        if not line.startswith(" "):
            runs = line.startswith("runfiles")
        elif runs:
            now["files"].append(line.split()[0])
    return packages


def main():
    args = [a for a in sys.argv[1:] if a != "--check"]
    if len(args) != 2:
        sys.exit(__doc__)
    db = tlpdb(args[0])
    collections_ = sorted(k for k in db if k.startswith("collection-"))
    collection = {}
    for c in collections_:
        for d in db[c]["depend"]:
            if not d.startswith("collection-"):
                collection.setdefault(d, c)
    # A development copy of a package has the files of the released one.
    names = sorted(p for p in collection if not p.endswith("-dev") and "." not in p)
    names = [p for p in names if db[p]["files"]]

    # Which of the packages with one file it is asked of: a file for LaTeX
    # first, then the package of its name, then the first.
    owners = {}
    for p in names:
        for f in db[p]["files"]:
            if not re.search(r"texmf-dist/(tex|bibtex|makeindex|fonts/(tfm|opentype|truetype))/", f):
                continue
            base = f.rsplit("/", 1)[1]
            stem, _, kind = base.partition(".")
            if kind != "tfm" and kind not in KINDS and not (kind == "tex" and stem == p):
                continue
            rank = (not re.search(r"/(latex|generic|bst|tfm|opentype|truetype)/", f), stem != p, p)
            if base not in owners or rank < owners[base]:
                owners[base] = rank
    owner = {f: r[2] for f, r in owners.items()}

    files = collections.defaultdict(list)
    for f, p in owner.items():
        if not f.endswith(".tfm"):
            files[p].append(f)

    # Debian's package of each: where most of its files are.
    votes = collections.defaultdict(collections.Counter)
    opened = gzip.open if args[1].endswith(".gz") else open
    with opened(args[1], "rt", encoding="utf-8", errors="replace") as contents:
        for line in contents:
            path, _, where = line.rstrip().rpartition(" ")
            if not re.match(r"usr/share/(texlive/texmf-dist|texmf|texlive)/", path):
                continue
            p = owner.get(path.rstrip().rsplit("/", 1)[1])
            if p:
                for w in where.split(","):
                    votes[p][w.rsplit("/", 1)[-1]] += 1
    most = lambda c: min(c, key=lambda k: (-c[k], k))
    debian = {p: most(v) for p, v in votes.items()}
    whole = {}
    for c in collections_:
        v = collections.Counter(debian[p] for p in names if collection[p] == c and p in debian)
        whole[c] = most(v) if v else "-"

    out = [f"@{c[11:]} {whole[c]}" for c in collections_]
    fonts, last = [], None
    for f in sorted(f for f in owner if f.endswith(".tfm")):
        if owner[f] != last:
            last = owner[f]
            fonts.append(f"~{f[:-4]} {last}")
    has = set(files) | {f.split()[1] for f in fonts}
    for p in names:
        if p not in has:
            continue
        where = str(collections_.index(collection[p]))
        if debian.get(p, whole[collection[p]]) != whole[collection[p]]:
            where += "=" + debian[p]
        short = sorted("." + f.split(".", 1)[1] if f.split(".", 1)[0] == p else f for f in files[p])
        out.append(" ".join([p, where, *short]))
    text = "\n".join(out + fonts) + "\n"
    if "--check" in sys.argv:
        sys.exit(None if OUT.read_text() == text else f"{OUT} is not what these say")
    OUT.parent.mkdir(exist_ok=True)
    OUT.write_text(text)
    print(f"{OUT}: {len(text)} bytes")


main()
