#!/usr/bin/env python3
"""Writes ../THIRD-PARTY-NOTICES: the licence texts and NOTICE files of the
crates `flashtex` links (through `flashtex preview`), as Cargo.lock pins them.

  third-party-notices.py            write the file
  third-party-notices.py --check    fail when it would change

Run it after Cargo.lock changes one of them; the test
`licenses::tests::the_notices_are_of_the_crates_in_the_lock` says when. The
file is compiled into the program (`flashtex licenses --third-party`) and
ships beside it (scripts/ci/package-cli.sh). The rules, what is allowed and
which text a crate needs, are typst-host/licenses/third_party.py's.
"""

import hashlib
import os
import sys

CRATE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ROOT = os.path.dirname(os.path.dirname(CRATE))
sys.dont_write_bytecode = True
sys.path.insert(0, os.path.join(ROOT, "typst-host", "licenses"))
import third_party as rules  # noqa: E402

OUT = os.path.join(CRATE, "THIRD-PARTY-NOTICES")
# Published without its licence file; the other crate of its repository
# (github.com/dropbox/rust-alloc-no-stdlib, one LICENSE for both) has it.
SAME_REPOSITORY = {"alloc-stdlib": "alloc-no-stdlib"}


def texts(p, pkgs):
    """[(file name, text)] a copy of this crate must carry."""
    if p["name"] in SAME_REPOSITORY:
        p = next(q for q in pkgs if q["name"] == SAME_REPOSITORY[p["name"]])
    d = os.path.dirname(p["manifest_path"])
    files = sorted(f for f in os.listdir(d) if os.path.isfile(os.path.join(d, f)))
    chosen = rules.choose(p["license"])
    if chosen is None:
        raise SystemExit("%s %s: licence %r is not allowed" % (p["name"], p["version"], p["license"]))
    out = [f for f in files if rules.LICENSE_FILE.match(f)]
    # Of a crate under either of two licences, the one chosen is enough.
    if chosen == ["MIT"] and any("MIT" in f.upper() for f in out):
        out = [f for f in out if "APACHE" not in f.upper()]
    if not out:
        covered = [a for a in rules.spdx_alternatives(p["license"]) if all(l in rules.STANDARD_TEXT for l in a)]
        if not covered:
            raise SystemExit("%s %s ships no licence file" % (p["name"], p["version"]))
        std = [rules.STANDARD_TEXT[l] for l in covered[0] if rules.STANDARD_TEXT[l]]
        std = [(os.path.basename(t), open(os.path.join(rules.HERE, t), encoding="utf-8").read()) for t in std]
    else:
        std = []
    out += [f for f in files if rules.NOTICE_FILE.match(f)] + rules.inner_licences(d)
    return std + [(f, open(os.path.join(d, f), encoding="utf-8", errors="replace").read()) for f in out]


def main():
    pkgs, _ = rules.graph(os.path.join(ROOT, "Cargo.toml"), "flashtex-build")
    seen, out = {}, ["flashtex links these crates, unmodified, from crates.io (Cargo.lock)."]
    for p in pkgs:
        if p["name"] in rules.FORBIDDEN_PACKAGES:
            raise SystemExit("%s is in the graph (GPL, DESIGN.md §3)" % p["name"])
        if p.get("source") is None:
            continue  # our own MIT code (the repository's LICENSE)
        out.append("\n" + "=" * 78 + "\n%s %s -- %s" % (p["name"], p["version"], p["license"]))
        for f, t in texts(p, pkgs):
            t = "\n".join(l.rstrip() for l in t.strip("\n\ufeff").splitlines())
            h = hashlib.sha256(t.encode()).hexdigest()
            if h in seen:
                out.append("%s: the same as %s" % (f, seen[h]))
            else:
                seen[h] = "%s's %s" % (p["name"], f)
                out.append("--- %s ---\n%s" % (f, t))
    text = "\n".join(out) + "\n"
    old = open(OUT, encoding="utf-8").read() if os.path.exists(OUT) else None
    if "--check" in sys.argv[1:]:
        if text != old:
            raise SystemExit("THIRD-PARTY-NOTICES is out of date: run crates/flashtex-build/scripts/third-party-notices.py")
        return
    with open(OUT, "w", encoding="utf-8") as fh:
        fh.write(text)


if __name__ == "__main__":
    main()
