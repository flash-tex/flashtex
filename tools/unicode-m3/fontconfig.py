#!/usr/bin/env python3
"""The fontconfig set-up under which xelatex (the oracle) finds the same
font files by name as the XeTeX port.

    python3 tools/unicode-m3/fontconfig.py --texlive TL --out DIR >> "$GITHUB_ENV"

writes DIR/fonts.conf and prints FONTCONFIG_FILE=, FLASHTEX_FONT_DIRS= and
FLASHTEX_CACHE_DIR= lines. Both engines see TeX Live's OpenType and TrueType
trees and the system's fonts (/etc/fonts/fonts.conf's directories).

Both engines see the same files, and where two share a name they pick the
same one: xelatex is handed fontconfig's FcFontList, whose order is a table
of 4099 buckets by a hash of each face's values (fclist.c), and XeTeX's font
manager keeps the first face it is handed for a name
(XeTeXFontMgr::addToMaps); the port lists its faces in that order on Linux
(crates/flashtex-xetex/src/fontmgr/fclist.rs, #2545). So no file is hidden
from either engine: an earlier version rejected the system's copies of the
files TeX Live ships (<rejectfont>), which only xelatex obeyed, and once the
port followed fontconfig's order it picked copies xelatex never saw (#2525).
The port is handed the system directories xelatex sees by fontconfig's
directory strings (the paths, part of the hash, are then the same).
"""
import argparse
import os
import sys
from xml.sax.saxutils import escape


def port_dirs():
    """The system directories the port scans by itself on Linux
    (font-discovery's `default_dirs`): fontconfig's defaults on Debian/Ubuntu."""
    home = os.path.expanduser("~")
    return ["/usr/share/fonts", "/usr/local/share/fonts",
            os.path.join(home, ".fonts"), os.path.join(home, ".local/share/fonts")]


def fontconfig_dirs():
    """The directories of the fonts the system's own fontconfig lists (fc-list
    under /etc/fonts/fonts.conf), which xelatex sees through the <include>,
    as fontconfig spells them.
    Elsewhere than Debian/Ubuntu they need not be under port_dirs(): on NixOS
    every one is in /nix/store (#2525)."""
    import subprocess
    env = {k: v for k, v in os.environ.items() if k != "FONTCONFIG_FILE"}
    try:
        out = subprocess.run(["fc-list", "-f", "%{file}\n"], env=env, capture_output=True,
                             text=True, timeout=120).stdout
    except (OSError, subprocess.SubprocessError) as e:
        print("fontconfig.py: warning: fc-list failed (%s); the port is handed only its "
              "own system directories" % e, file=sys.stderr)
        return []
    return sorted({os.path.dirname(f) for f in out.splitlines() if os.path.isabs(f)})


def outside(dirs, roots):
    """The directories of `dirs` under none of `roots` (compared both as given
    and with symbolic links resolved)."""
    def under(d, r):
        return d == r or d.startswith(r.rstrip("/") + "/")

    def forms(p):
        return {p, os.path.realpath(p)}
    return [d for d in dirs
            if not any(under(a, b) for r in roots for a in forms(d) for b in forms(r))]


def system_dirs(tl_dirs=()):
    """Every system font directory xelatex can see: the port's own and
    fontconfig's. A system fontconfig may already include TeX Live's own font
    tree (TeX Live's 09-texlive-fonts.conf set-up); those directories are TeX
    Live's, not the system's, and are left out (REVIEW-5 on #2526)."""
    return port_dirs() + outside(outside(fontconfig_dirs(), port_dirs()), list(tl_dirs))


def config(tl_dirs, cache_dir):
    lines = ['<?xml version="1.0"?>',
             '<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">',
             "<fontconfig>",
             '  <include ignore_missing="yes">/etc/fonts/fonts.conf</include>']
    lines += ["  <dir>%s</dir>" % escape(d) for d in tl_dirs]
    lines += ["  <cachedir>%s</cachedir>" % escape(cache_dir), "</fontconfig>", ""]
    return "\n".join(lines)


def _self_test():
    text = config(["/tl/opentype", "/tl/truetype"], "/c")
    assert text.index("<include") < text.index("<dir>/tl/opentype</dir>")
    assert "rejectfont" not in text
    # NixOS: fontconfig's directories are in /nix/store, not under the port's own
    assert outside(["/nix/store/x-gyre/share/fonts", "/usr/share/fonts/truetype", "/usr/share/fontsx"],
                   ["/usr/share/fonts"]) == ["/nix/store/x-gyre/share/fonts", "/usr/share/fontsx"]


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--texlive", help="TeX Live's root (the one with texmf-dist/)")
    ap.add_argument("--out", help="directory for fonts.conf and the caches")
    ap.add_argument("--self-test", action="store_true")
    a = ap.parse_args(argv)
    _self_test()
    if a.self_test:
        print("fontconfig.py: ok", file=sys.stderr)
        return 0
    if not (a.texlive and a.out):
        ap.error("--texlive and --out are required")
    tl_dirs = [os.path.join(a.texlive, "texmf-dist", "fonts", x) for x in ("opentype", "truetype")]
    os.makedirs(a.out, exist_ok=True)
    sys_dirs = system_dirs(tl_dirs)
    path = os.path.join(a.out, "fonts.conf")
    with open(path, "w") as f:
        f.write(config(tl_dirs, os.path.join(a.out, "fc-cache")))
    print("fontconfig.py: %s" % path, file=sys.stderr)
    print("FONTCONFIG_FILE=%s" % path)
    # The system directories the port does not scan by itself go after TeX
    # Live's, so both engines see the same system fonts (NixOS: #2525).
    print("FLASHTEX_FONT_DIRS=%s" % ":".join(tl_dirs + outside(sys_dirs, port_dirs())))
    print("FLASHTEX_CACHE_DIR=%s" % os.path.join(a.out, "flashtex-cache"))
    return 0


if __name__ == "__main__":
    sys.exit(main())
