#!/usr/bin/env python3
"""Differential parity fuzzer: generated plain-TeX documents, FlashTeX vs pdfTeX. MIT.

    python3 tools/fuzz-parity/fuzz.py --candidate BIN [--oracle pdftex]
        --seeds 0:200 [--workers 2] [--out DIR] [--timeout 60]

Each seed is one document from gen.py. Both engines run it through the
lockstep `capture()` (`-ini -etex`, nonstopmode, no -halt-on-error, same
argv[0], SOURCE_DATE_EPOCH=0) in separate directories, and three things
are compared, per P-T1/P-T2 (DESIGN §1.1):
  * the exit code;
  * the log, normalised by tools/lockstep (`compared_lines`: banner, paths,
    dates and the §1.1 accounting lines replaced), which carries every
    \\showbox / \\showlists / tracing line and every shipped box;
  * the output file: byte-identical, else for a PDF tools/parity's
    `compare_pt2` (qpdf-normalised content streams, fonts, resources).
Every non-equal seed is written to OUT/<class>/<seed>/ with both logs and
a first-difference report. The run prints one summary line and writes
OUT/summary.json. Exit 0 when every seed was equal, 1 otherwise.
"""
import argparse
import concurrent.futures
import importlib.util
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.path.insert(0, os.path.join(HERE, "..", "parity"))
import gen  # noqa: E402
import gen_align  # noqa: E402

# --grammar: which generator makes the documents.
GRAMMARS = {"default": gen, "align": gen_align,
            # the documents fuzz_replay.py --grammar align-plain also runs
            "align-plain": type("AlignPlain", (), {"generate": staticmethod(gen_align.generate_plain)})}

_spec = importlib.util.spec_from_file_location(
    "lockstep_run", os.path.join(HERE, "..", "lockstep", "run.py"))
lockstep = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(lockstep)

# Shell escape fully off for both engines (a generated \write18 never runs).
SHELL_OFF = "-cnf-line=shell_escape=f"
if SHELL_OFF not in lockstep.ENGINE_SHELL_FLAGS:
    lockstep.ENGINE_SHELL_FLAGS.append(SHELL_OFF)

FSIZE_LIMIT = 64 * 1024 * 1024
# Classes that are not a difference between the engines.
NEUTRAL = ("equal", "equal-pt2", "both-hang", "both-signal")
DIGITS = re.compile(r"\d+")
DOC_MTIME = 1000000000  # 2001-09-09T01:46:40Z
# kpathsea's mktex scripts off for both engines: a missing TFM or PK would
# run METAFONT, write missfont.log and the TeX tree, and interleave a child's
# output with the engine's at a point that depends on stdout buffering.
NO_MKTEX = {"MKTEXTFM": "0", "MKTEXPK": "0", "MKTEXMF": "0", "MKTEXTEX": "0"}
# kpathsea's refusal under openin_any/openout_any, which it writes to stderr
# as one "\n<program>: Not ... check).\n" (tex-file.c). The capture merges
# stderr into stdout, so where it lands depends on when each engine last
# flushed stdout; it is taken out of the terminal and compared on its own.
KPSE_MSG = re.compile(r"\n([^\n]*: Not (?:writing to|reading from) [^\n]*"
                      r" \(open(?:in|out)_any = [^\n]*\)\.)\n")


def split_kpse(terminal):
    """(terminal without kpathsea's refusals, the refusals in order)."""
    return KPSE_MSG.sub("", terminal), KPSE_MSG.findall(terminal)


def cap_output():
    try:
        import resource
        resource.setrlimit(resource.RLIMIT_FSIZE, (FSIZE_LIMIT, FSIZE_LIMIT))
    except (ImportError, ValueError, OSError):
        pass


def run_one(engine, text, workdir, timeout, env=None, fmt=None):
    os.makedirs(workdir, exist_ok=True)
    tex = os.path.join(workdir, "doc.tex")
    with open(tex, "w", encoding="latin-1") as fh:
        fh.write(text)
    # One modification time for both engines' copies (\pdffilemoddate).
    os.utime(tex, (DOC_MTIME, DOC_MTIME))
    try:
        cap = lockstep.capture("doc.tex", engine, workdir, fmt=fmt,
                               extra_env=dict(NO_MKTEX, **(env or {})),
                               timeout=timeout, halt_on_error=False)
    except subprocess.TimeoutExpired:
        return None
    out = None
    for ext in ("pdf", "dvi"):
        p = os.path.join(workdir, "doc." + ext)
        if os.path.exists(p):
            out = p
    return cap, out


def first_diff(a, b):
    for i, (x, y) in enumerate(zip(a, b)):
        if x != y:
            return i, x, y
    if len(a) != len(b):
        i = min(len(a), len(b))
        return i, (a[i] if i < len(a) else "<EOF>"), (b[i] if i < len(b) else "<EOF>")
    return None


def signature(kind, detail):
    return kind + ":" + DIGITS.sub("#", detail)[:160]


def doc_fmt(text):
    """The format a document runs under: pdflatex for a LaTeX document."""
    return "pdflatex" if "\\documentclass" in text else None


# The classes that mean "the engines differ", which a second oracle run checks.
DIFFERS = ("log", "rc", "output", "pdf", "dvi", "terminal")


def outcome(r):
    """What one run showed, for comparing a run with a rerun of itself."""
    cap, out = r
    data = None
    if out:
        with open(out, "rb") as fh:
            data = fh.read()
    return (cap.returncode, lockstep.compared_lines(cap.log), split_kpse(cap.terminal), data)


def compare(text, candidate, oracle, work, timeout, formats=None):
    """`compare_once`, and when the engines differ, the oracle once more:
    a run whose oracle does not repeat itself (uninitialised memory in
    pdfTeX's C parts: a `\\pdfcopyfont`'s DVI checksum) is
    `oracle-nondet`, not a difference."""
    res = compare_once(text, candidate, oracle, work, timeout, formats)
    first = res.pop("_oracle", None)
    if res.get("cls") in DIFFERS and first is not None:
        again = run_one(oracle, text, os.path.join(work, "oracle-again"), timeout, fmt=doc_fmt(text))
        if again is None or outcome(again) != outcome(first):
            res.update(cls="oracle-nondet", sig="oracle-nondet:" + res.get("sig", "")[:120])
    return res


def compare_once(text, candidate, oracle, work, timeout, formats=None):
    """Run both engines on text; return a result dict (cls, sig, detail).

    A LaTeX document runs as -fmt=pdflatex: the oracle with TeX Live's
    format, the candidate with the one in `formats` (FLASHTEX_FORMATS,
    passed to the candidate only)."""
    fmt = doc_fmt(text)
    cand_env = {"FLASHTEX_FORMATS": formats} if fmt and formats else None
    od, cd = os.path.join(work, "oracle"), os.path.join(work, "candidate")
    ro = run_one(oracle, text, od, timeout, fmt=fmt)
    rc = run_one(candidate, text, cd, timeout, cand_env, fmt=fmt)
    if ro is None and rc is None:
        return {"cls": "both-hang"}
    if ro is None or rc is None:
        side = "oracle" if ro is None else "candidate"
        return {"cls": "timeout", "sig": "timeout:" + side}
    (co, po), (cc, pc) = ro, rc
    res = {"rc": [co.returncode, cc.returncode], "logs": (co.log, cc.log), "_oracle": ro}
    if cc.returncode < 0 and co.returncode == cc.returncode:
        # Both killed by the same signal: in practice SIGXFSZ, both logs
        # hit the 64 MiB cap in a runaway loop. Not a difference.
        res.update(cls="both-signal", sig="both-signal:%d" % cc.returncode)
        return res
    if co.returncode < 0:
        # pdfTeX itself died (a segfault on some error-recovery paths): no
        # behaviour to match, but worth a look (and a report upstream).
        res.update(cls="oracle-crash", sig="oracle-crash:%d" % co.returncode)
        return res
    if cc.returncode < 0 or cc.returncode == 101:
        res.update(cls="candidate-crash", sig="crash:%d" % cc.returncode)
        return res
    lo, lc = lockstep.compared_lines(co.log), lockstep.compared_lines(cc.log)
    d = first_diff(lo, lc)
    if d is not None:
        i, x, y = d
        res.update(cls="log", sig=signature("log", x + " || " + y),
                   detail={"line": i + 1, "oracle": x, "candidate": y,
                           "context": lo[max(0, i - 8):i]})
        return res
    if co.returncode != cc.returncode:
        res.update(cls="rc", sig="rc:%d/%d" % (co.returncode, cc.returncode))
        return res
    if (po is None) != (pc is None):
        res.update(cls="output", sig="output-missing:" + ("oracle" if po is None else "candidate"))
        return res
    if po is not None:
        with open(po, "rb") as f1, open(pc, "rb") as f2:
            same = f1.read() == f2.read()
        if not same:
            if po.endswith(".pdf") and pc.endswith(".pdf"):
                import tiers  # tools/parity; imported lazily (qpdf is only needed here)
                rec = tiers.compare_pt2(po, pc, os.path.join(work, "pt2"))
                if not rec.get("ok"):
                    res.update(cls="pdf", sig=signature("pdf", json.dumps(rec.get("first_page", rec.get("why", "")))),
                               detail=rec)
                    return res
                res["pdf_bytes_differ"] = True
            else:
                res.update(cls="dvi", sig="dvi-bytes")
                return res
    (to, ko), (tc, kc) = split_kpse(co.terminal), split_kpse(cc.terminal)
    d = first_diff(ko, kc)
    if d is not None:
        i, x, y = d
        res.update(cls="terminal", sig=signature("kpse-msg", x + " || " + y),
                   detail={"message": i + 1, "oracle": x, "candidate": y})
        return res
    to, tc = to.split("\n"), tc.split("\n")
    d = first_diff(to, tc)
    if d is not None:
        i, x, y = d
        res.update(cls="terminal", sig=signature("terminal", x + " || " + y),
                   detail={"line": i + 1, "oracle": x, "candidate": y})
        return res
    res["cls"] = "equal-pt2" if res.get("pdf_bytes_differ") else "equal"
    return res


def fuzz_seed(seed, args):
    doc = GRAMMARS[args.grammar].generate(
        seed, latex=(True if args.latex else None) if args.formats else False)
    text = doc.render()
    work = tempfile.mkdtemp(prefix="fzp-%d-" % seed, dir=args.tmp)
    try:
        res = compare(text, args.candidate, args.oracle, work, args.timeout, args.formats)
    finally:
        if not args.keep:
            shutil.rmtree(work, ignore_errors=True)
    logs = res.pop("logs", None)
    if res["cls"] not in NEUTRAL:
        d = os.path.join(args.out, res["cls"], str(seed))
        os.makedirs(d, exist_ok=True)
        with open(os.path.join(d, "doc.tex"), "w", encoding="latin-1") as fh:
            fh.write(text)
        if logs:
            for name, log in zip(("oracle.log", "candidate.log"), logs):
                with open(os.path.join(d, name), "w", encoding="utf-8") as fh:
                    fh.write(log)
        with open(os.path.join(d, "result.json"), "w") as fh:
            json.dump(res, fh, indent=1, default=str)
    res["seed"] = seed
    return res


def parse_seeds(spec):
    a, _, n = spec.partition(":")
    return range(int(a), int(a) + int(n or 1))


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--candidate", required=True)
    ap.add_argument("--oracle", default="pdftex")
    ap.add_argument("--seeds", default="0:50", help="START:COUNT")
    ap.add_argument("--workers", type=int, default=2)
    ap.add_argument("--out", default="fuzz-parity-out")
    ap.add_argument("--tmp", default=None)
    ap.add_argument("--timeout", type=float, default=60)
    ap.add_argument("--keep", action="store_true")
    ap.add_argument("--latex", action="store_true",
                    help="only LaTeX documents (needs --formats)")
    ap.add_argument("--grammar", choices=sorted(GRAMMARS), default="default",
                    help="align: gen_align.py (alignments, page builder, output routines); "
                         "align-plain: its documents with \\measure calls, which fuzz_replay.py also runs")
    ap.add_argument("--formats", default=None,
                    help="dir holding the candidate's own pdflatex.fmt; without it no LaTeX documents")
    args = ap.parse_args(argv)
    if args.formats:
        args.formats = os.path.abspath(args.formats)
    args.oracle = shutil.which(args.oracle) or args.oracle
    args.candidate = os.path.abspath(args.candidate)
    cap_output()
    os.makedirs(args.out, exist_ok=True)
    results = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=max(1, min(args.workers, 2))) as ex:
        for r in ex.map(lambda s: fuzz_seed(s, args), parse_seeds(args.seeds)):
            results.append(r)
            if r["cls"] not in NEUTRAL:
                print("seed %d: %s %s" % (r["seed"], r["cls"], r.get("sig", "")), flush=True)
    counts = {}
    sigs = {}
    for r in results:
        counts[r["cls"]] = counts.get(r["cls"], 0) + 1
        if r["cls"] not in NEUTRAL:
            sigs.setdefault(r.get("sig", r["cls"]), []).append(r["seed"])
    with open(os.path.join(args.out, "summary.json"), "w") as fh:
        json.dump({"counts": counts, "signatures": sigs}, fh, indent=1)
    print("%d seeds: %s; %d distinct signatures" % (
        len(results), ", ".join("%s %d" % kv for kv in sorted(counts.items())), len(sigs)))
    return 0 if sum(counts.get(c, 0) for c in NEUTRAL) == len(results) else 1


if __name__ == "__main__":
    sys.exit(main())
