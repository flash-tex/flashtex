#!/usr/bin/env python3
"""Inputs of the Unicode-mode preview-parity sweep (lane UNICODE-PREVIEW-QA).

The Mac preview draws what `flashtex-host-unicode` streams (display-list-v3,
native OpenType/TrueType fonts with glyph-id codes, spec §11.1). Nothing
compared that preview with what xelatex prints until a page of glyph ids
was drawn as character codes (#1759). This script compiles every case of
`unicode-cases/` (fonts, unicode-math, RTL, Devanagari, CJK, colour, links,
images, TikZ, rotations, transparency) three ways and leaves, per case,
what `UnicodePreviewParityTests` (apps/mac) compares:

    <work>/<case>/display.dl3   the frames the host sent, as the app gets them
                                (dl3-client --save, font formats as the app's)
    <work>/<case>/flashtex.pdf  FlashTeX's own PDF of that same compile
    <work>/<case>/oracle.pdf    TeX Live's xelatex's PDF (two runs), when
                                xelatex is installed; absent otherwise
    <work>/<case>/run.json      the client's report (status, pages, timings)

    python3 tools/displaylist/unicode_preview_parity.py \\
        [--host crates/flashtex-xetex/target/release/flashtex-host-unicode] \\
        [--client target/release/dl3-client] [--work target/dl3-unicode] \\
        [--only 'u0*'] [--jobs 3] [--xelatex PATH|none] [--cases-dir DIR] [--resume]

Then `cd apps/mac && FLASHTEX_DL3_UNICODE=<work> swift test --filter
UnicodePreviewParityTests`. Oracle tooling only: xelatex (MacTeX) is never
in the product path; without it the oracle comparison is skipped and the
preview is still compared with FlashTeX's PDF. Exit status 1 when a case
did not compile to a display list with pages.
"""

import argparse
import fnmatch
import hashlib
import json
import os
import shutil
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))
CASES = os.path.join(HERE, "unicode-cases")
# The app's COMPILE (EngineV3Session.request): these formats' programs travel.
FONT_FORMATS = "type3,truetype,opentype"
# ... and the optional families it accepts in HELLO (DL3.previewAccept in
# apps/mac/Sources/FlashTeXDisplayListV3/DisplayListV3.swift, without
# progress-v1): shadings, alpha, soft masks, patterns, stroked glyphs and the
# form and image states arrive as items, as the app gets them, not as
# incomplete pages. UnicodePreviewParityTests checks each run.json's list
# against DL3.previewAccept.
APP_ACCEPT = ("diag-v1,span-shift-v1,shading,form-state,alpha,soft-mask,pattern,line-state,"
              "shading-pattern,image-state")


def env():
    e = dict(os.environ)
    e.setdefault("SOURCE_DATE_EPOCH", "0")
    e.setdefault("FORCE_SOURCE_DATE", "1")
    return e


# The files whose change makes flashtex-host-unicode run the engine again
# (crates/flashtex-xetex/src/host/compile.rs, PASS_FILES and MAX_PASSES):
# the oracle runs xelatex by the same rule, so a document whose contents
# need a third run (a table of contents that moves a section to the next
# page) is compared converged with converged.
PASS_FILES = ("aux", "toc", "lof", "lot", "out", "nav", "snm", "vrb", "loa", "thm")
MAX_PASSES = 5


def pass_state(d, job="main"):
    state = []
    for e in PASS_FILES:
        try:
            with open(os.path.join(d, job + "." + e), "rb") as f:
                state.append(f.read())
        except OSError:
            state.append(None)
    return state


def stage(case, d):
    """The case's files into the empty directory `d`; its main file's name.
    A case is `NAME.tex` (staged as main.tex) or a directory `NAME/` holding
    `NAME.tex` and the files it reads (tools/unicode-m3/corpus.py's layout)."""
    shutil.rmtree(d, ignore_errors=True)
    if os.path.isdir(case):
        shutil.copytree(case, d)
        return os.path.basename(case) + ".tex"
    os.makedirs(d)
    shutil.copy(case, os.path.join(d, "main.tex"))
    return "main.tex"


def oracle(xelatex, case, work):
    """xelatex until its auxiliary files stop changing (at most five runs,
    as the host), its PDF to <work>/oracle.pdf."""
    d = os.path.join(work, "xelatex")
    main = stage(case, d)
    job = main[:-4]
    for _ in range(MAX_PASSES):
        before = pass_state(d, job)
        try:
            r = subprocess.run([xelatex, "-interaction=nonstopmode", main], cwd=d, env=env(),
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=600)
        except subprocess.TimeoutExpired:
            return "xelatex timed out"
        if pass_state(d, job) == before:
            break
    pdf = os.path.join(d, job + ".pdf")
    if not os.path.exists(pdf):
        return "xelatex wrote no PDF (exit %d)" % r.returncode
    shutil.copy(pdf, os.path.join(work, "oracle.pdf"))
    return None


def engine(host, client, case, work, accept=APP_ACCEPT):
    """One `flashtex-host-unicode` (`--once`) and one compile through it, as
    the app's: format xelatex, the app's font formats. The frames go to
    display.dl3, DONE's PDF to flashtex.pdf."""
    src = os.path.join(work, "src")
    out = os.path.join(work, "out")
    main = stage(case, src)
    shutil.rmtree(out, ignore_errors=True)
    os.makedirs(out)
    # A short socket path (sun_path is 104 bytes on macOS).
    # Unique per case: names that share a prefix run in parallel.
    sock = "/tmp/ftx-up-%d-%s.sock" % (os.getpid(), hashlib.sha1(work.encode()).hexdigest()[:12])
    if os.path.exists(sock):
        os.remove(sock)
    with open(os.path.join(work, "host.log"), "wb") as log:
        h = subprocess.Popen([host, "--socket", sock, "--once", "--accept-timeout", "900"],
                             env=env(), stdout=log, stderr=subprocess.STDOUT)
    try:
        t = time.time()
        while not os.path.exists(sock):
            if h.poll() is not None:
                return "the host exited (%d) before listening" % h.returncode, None
            if time.time() - t > 900:
                return "the host did not listen", None
            time.sleep(0.05)
        try:
            r = subprocess.run([client, "--socket", sock, "--root", src, "--main", main,
                                "--format", "xelatex", "--font-formats", FONT_FORMATS, "--accept", accept,
                                "--output-dir", out, "--save", os.path.join(work, "display.dl3"),
                                "--diag", os.path.join(work, "diag.jsonl"), "--quiet"],
                               env=env(), capture_output=True, text=True, timeout=900)
        except subprocess.TimeoutExpired:
            h.kill()
            return "the compile did not finish in 900 s", None
        line = r.stdout.strip().splitlines()[-1] if r.stdout.strip() else "{}"
        try:
            rep = json.loads(line)
        except ValueError:
            rep = {"raw": line}
        rep["accept"] = accept.split(",")
        rep["client_exit"] = r.returncode
        rep["client_stderr"] = r.stderr[-2000:]
        pdf = (rep.get("host") or {}).get("pdf")
        if pdf and os.path.exists(pdf):
            shutil.copy(pdf, os.path.join(work, "flashtex.pdf"))
        if r.returncode != 0 or not rep.get("pages"):
            return "the compile sent no pages (client exit %d)" % r.returncode, rep
        if not os.path.exists(os.path.join(work, "flashtex.pdf")):
            return "DONE named no PDF", rep
        return None, rep
    finally:
        try:
            h.wait(timeout=30)
        except subprocess.TimeoutExpired:
            h.kill()
            h.wait()
        if os.path.exists(sock):
            os.remove(sock)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--host", default=os.path.join(REPO, "crates/flashtex-xetex/target/release/flashtex-host-unicode"))
    ap.add_argument("--client", default=os.path.join(REPO, "target/release/dl3-client"))
    ap.add_argument("--work", default=os.path.join(REPO, "target/dl3-unicode"))
    ap.add_argument("--only", default="*")
    ap.add_argument("--cases-dir", default=CASES,
                    help="the cases (default unicode-cases/): NAME.tex files and NAME/ directories holding NAME.tex")
    ap.add_argument("--jobs", type=int, default=3)
    ap.add_argument("--resume", action="store_true", help="keep the cases that already have a run.json in --work")
    ap.add_argument("--xelatex", default=None, help="the oracle (default: xelatex on PATH); 'none' skips it")
    a = ap.parse_args()
    for exe in (a.host, a.client):
        if not os.access(exe, os.X_OK):
            sys.exit("not built: %s" % exe)
    xelatex = None if a.xelatex == "none" else (a.xelatex or shutil.which("xelatex"))
    if not xelatex:
        print("no xelatex: the oracle comparison will be skipped", file=sys.stderr)
    def is_case(f):
        p = os.path.join(a.cases_dir, f)
        if os.path.isdir(p):
            return os.path.isfile(os.path.join(p, f + ".tex")) and fnmatch.fnmatch(f, a.only)
        return f.endswith(".tex") and fnmatch.fnmatch(f[:-4], a.only)
    cases = sorted(f for f in os.listdir(a.cases_dir) if is_case(f))
    os.makedirs(a.work, exist_ok=True)

    def one(name):
        name_ = name[:-4] if name.endswith(".tex") else name
        work = os.path.join(a.work, name_)
        done = os.path.join(work, "run.json")
        if a.resume and os.path.exists(done):
            with open(done) as f:
                return json.load(f)
        os.makedirs(work, exist_ok=True)
        for f in ("display.dl3", "flashtex.pdf", "oracle.pdf"):
            if os.path.exists(os.path.join(work, f)):
                os.remove(os.path.join(work, f))
        tex = os.path.join(a.cases_dir, name)
        t = time.time()
        err, rep = engine(a.host, a.client, tex, work)
        t_engine = time.time() - t
        oerr = oracle(xelatex, tex, work) if xelatex else "no xelatex"
        row = {"case": name_, "engine_error": err, "oracle_error": oerr,
               "engine_s": round(t_engine, 2), "report": rep}
        with open(os.path.join(work, "run.json"), "w") as f:
            json.dump(row, f, indent=1)
        return row

    # The first case alone: the host builds and caches xelatex.fmt once.
    rows = [one(cases[0])] if cases else []
    with ThreadPoolExecutor(max(1, a.jobs)) as ex:
        rows += list(ex.map(one, cases[1:]))
    bad = 0
    for r in rows:
        rep = r["report"] or {}
        print("%-24s %s  pages %s  %.1fs  oracle: %s" % (
            r["case"], "ok " if not r["engine_error"] else "ERR", rep.get("pages"), r["engine_s"],
            "ok" if not r["oracle_error"] else r["oracle_error"]))
        if r["engine_error"]:
            bad += 1
            print("    engine: %s" % r["engine_error"])
    with open(os.path.join(a.work, "runs.json"), "w") as f:
        json.dump(rows, f, indent=1)
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
