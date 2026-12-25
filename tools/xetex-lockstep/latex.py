#!/usr/bin/env python3
"""xelatex documents: P-T1 and XDV of the XeTeX port against TeX Live's xelatex.

Phase S1's third gate (docs/design/xetex/PLAN.md §3, S1): `xelatex`
documents with `fontspec`, compared with `xelatex -no-pdf`. TeX Live 2026's
xetex is the oracle only; it never runs in the product path.

Each engine first builds its own `xelatex.fmt` the way fmtutil does
(`-ini -jobname=xelatex -progname=xelatex -etex xelatex.ini`). Then every
case of `latex-cases/` runs with each engine and its own format, in its own
directory, twice: an untraced pass (for the `.aux` file), then a traced
pass as tools/parity's P-T1 capture runs it (`\\tracingall`,
`\\tracingonline=1`, unlimited `\\showbox...`, `max_print_line=10000`,
`error_line=254`, `SOURCE_DATE_EPOCH=0`, `FORCE_SOURCE_DATE=1`). The traced
log is compared line for line after tools/lockstep's normalisation and
accounting rule (DESIGN.md §1.1), the exit statuses must match, and the XDV
files must be byte-identical after the two normalisations of run.py
(PLAN.md §3.5).

    python3 tools/xetex-lockstep/latex.py --engine <bin> [--cases 'l00*'] [--jobs N] [--keep]
    python3 tools/xetex-lockstep/latex.py --engine <bin> --cases-dir DIR [--json OUT]

`--cases-dir DIR` (repeatable) takes the cases from DIR instead of
`latex-cases/`: each `NAME.tex`, and each directory `NAME/` holding
`NAME.tex` with the files it reads (tools/unicode-m3/corpus.py writes these).
Such a directory may hold `.m3case.json`: `firstline`, TeX code put ahead of
`\\input{NAME}` on the first line of every run of both engines (the effective
source of a `[fonts]` project, PROPOSAL.md §4.5), and `trace`, `full` (the
default: `\\tracingall`, as above) or `boxes` (`\\tracingoutput` and the box
dumps at every `\\shipout`, without `\\tracingall`'s macro trace: for long
documents, reported as such).
"""
import argparse
import fnmatch
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import run as X  # noqa: E402  (tools/xetex-lockstep/run.py)

LS = X.LS
CASES = os.path.join(HERE, "latex-cases")
FMT_ARGS = ["-ini", "-jobname=xelatex", "-progname=xelatex", "-etex", "xelatex.ini"]
RUN_ARGS = ["-fmt=xelatex", "-no-pdf", "-interaction=nonstopmode",
            "-cnf-line=max_print_line=10000", "-cnf-line=error_line=254"]
TRACE = ("\\tracingall\\tracingonline=1"
         "\\showboxdepth=2147483647\\showboxbreadth=2147483647\\input{%s}")
TRACE_PREFIX = {
    "full": "\\tracingall\\tracingonline=1\\showboxdepth=2147483647\\showboxbreadth=2147483647",
    "boxes": "\\tracingoutput=1\\tracingonline=1\\showboxdepth=2147483647\\showboxbreadth=2147483647",
}
META = ".m3case.json"


def find_cases(dirs):
    """{name: path} of the cases in `dirs`: `NAME.tex` files and `NAME/`
    directories holding `NAME.tex`."""
    out = {}
    for d in dirs:
        for fn in sorted(os.listdir(d)):
            p = os.path.join(d, fn)
            if fn.endswith(".tex") and os.path.isfile(p):
                out[fn[:-4]] = p
            elif os.path.isdir(p) and os.path.isfile(os.path.join(p, fn + ".tex")):
                out[fn] = p
    return out


def case_meta(src):
    p = os.path.join(src, META)
    if os.path.isdir(src) and os.path.isfile(p):
        with open(p, encoding="utf-8") as f:
            return json.load(f)
    return {}


def stage(src, name, d):
    """Copy case `name` from `src` (a file or a directory) into `d`."""
    os.makedirs(d, exist_ok=True)
    if os.path.isdir(src):
        shutil.copytree(src, d, dirs_exist_ok=True, symlinks=True,
                        ignore=shutil.ignore_patterns(META, "expect.json"))
    else:
        shutil.copy(src, os.path.join(d, name + ".tex"))


# DESIGN.md §4.5 pins the random seed, as tools/parity/capture.py's SEED does
# for pdfTeX: XeTeX also seeds \\uniformdeviate (l3kernel's \\int_rand,
# tagpdf's namespace id, pgf's random numbers) from the clock, under
# SOURCE_DATE_EPOCH too, so such a document differed from itself between runs
# (TeX Live's tagpdf examples, ltxtalk, xltabular and JeuxCartes documentation
# in lane PARITY-HUNT's session F). Every run of both engines starts its first
# line with this; XeTeX's name for pdfTeX's \\pdfsetrandomseed is \\setrandomseed.
SEED = "\\setrandomseed 1\\relax"


def doc_arg(name, meta, traced):
    """The last argument of a run: the main file, after the random seed and
    the case's first-line code (the host's `preamble\\input{main.tex}`),
    traced or not."""
    first = meta.get("firstline", "")
    if traced:
        return SEED + TRACE_PREFIX[meta.get("trace", "full")] + first + "\\input{%s}" % name
    return SEED + first + "\\input{%s.tex}" % name


def env_for(fmt_dir):
    env = X.pinned_env()
    env["TEXFORMATS"] = fmt_dir + ":"
    return env


def link(binary, d, name):
    os.makedirs(d, exist_ok=True)
    target = os.path.realpath(shutil.which(binary) or binary)
    p = os.path.join(d, name)
    if os.path.lexists(p):
        os.remove(p)
    os.symlink(target, p)
    return p


def build_format(binary, d):
    """xelatex.fmt in `d`, as fmtutil builds it; (seconds, exit status, log)."""
    exe = link(binary, os.path.join(d, ".bin"), "xetex")
    t = time.time()
    r = subprocess.run([exe] + FMT_ARGS, cwd=d, env=X.pinned_env(),
                       stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    log = open(os.path.join(d, "xelatex.log"), encoding="utf-8",
               errors="surrogateescape").read() if os.path.exists(
                   os.path.join(d, "xelatex.log")) else ""
    return time.time() - t, r.returncode, log


def accept_unreadable_font_paths(a, b):
    """TeX Live's xetex sometimes prints freed memory as the file of a font
    it found by name (`\\XeTeXtracingfonts`): `Requested font "Fira Math
    Regular/OT" at 10.94997pt` and then ` -> ^^/^^_^^M-V^^^`, other bytes on
    every run (measured on x86_64-linux, 2026-11-16: five TeX Live documents,
    two runs of one gave different bytes). Nothing can equal that; where the
    reference's ` -> ` line has no file name in it (empty, `^^` notation, or
    no `.`) and the candidate names an absolute path after the same request,
    the candidate's line is taken as equal. The bytes may hold the
    document's `\\newlinechar`, so the reference's garbage may go on for a
    line or two; such a line (again no file name in it) is dropped from the
    reference when the lines after it match the candidate's again. Returns
    how many were taken (shown in the report, not hidden)."""
    def unreadable(t):
        return t == "" or "^^" in t or "." not in t

    n = 0
    i = 1
    while i < min(len(a), len(b)):
        if (a[i - 1] == b[i - 1] and a[i - 1].startswith('Requested font "')
                and a[i].startswith(" -> ") and b[i].startswith(" -> /") and a[i] != b[i]
                and unreadable(a[i][4:])):
            b[i] = a[i]
            n += 1
            # the garbage's own line breaks
            k = 0
            while (k < 3 and len(a) > len(b) and i + 1 < len(a) and i + 1 < len(b)
                   and a[i + 1] != b[i + 1] and a[i + 1] != "" and unreadable(a[i + 1])
                   and a[i + 2:i + 5] == b[i + 1:i + 4]):
                del a[i + 1]
                k += 1
        i += 1
    return n


# A date of the wall clock while the case ran: `\filemoddate` of a file
# the run itself wrote. hyperxmp takes the document's date from
# `\filemoddate{\jobname.log}` under xetex (no `\pdfcreationdate`), so
# its XMP packet holds the second the log was opened (TeX Live's dvipdfmx
# manual, ltximg, rec-thy, zennote); tagpdf's `ex-AF-file` embeds a file
# its first pass writes, with that file's ModDate. FORCE_SOURCE_DATE does
# not pin a file's time (texmfmp.c's `getfilemoddate` only prints it in
# UTC), and the two engines run seconds apart. XMP (`2026-12-25T19:54:37Z`,
# hyperxmp's CreateDate without the `Z`) and PDF (`D:20261225195437Z`)
# spellings, in UTC (the pinned TZ). hyperxmp seeds its InstanceID's
# random numbers with that date (`\hyxmp@def@InstanceID`), so an
# `xmpMM:InstanceID` is taken too, once a date of the same file has been.
CLOCK_RE = re.compile(rb"D:(\d{4})(\d\d)(\d\d)(\d\d)(\d\d)(\d\d)Z"
                      rb"|(\d{4})-(\d\d)-(\d\d)T(\d\d):(\d\d):(\d\d)Z?")
INSTANCE_RE = re.compile(rb"<xmpMM:InstanceID>uuid:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-"
                         rb"[0-9a-f]{4}-[0-9a-f]{12}</xmpMM:InstanceID>")


def _clock_time(m):
    import calendar
    g = [int(x) for x in (m.groups()[:6] if m.group(1) else m.groups()[6:])]
    try:
        return calendar.timegm((g[0], g[1], g[2], g[3], g[4], g[5], 0, 0, 0))
    except (ValueError, OverflowError):
        return None


def accept_run_clock(a, b, window):
    """Take the candidate's wall-clock dates as equal to the reference's:
    where `a` (the reference's bytes) holds a date at the same offset as
    `b` (the candidate's) and both dates fall in `window` (start, end) in
    seconds since the epoch, the time the case ran, `b`'s date is replaced
    with `a`'s. Any other difference stays, a date outside the run (a fixed
    date, SOURCE_DATE_EPOCH's 1970) included. Returns (new b, how many)."""
    lo, hi = window
    out = bytearray(b)
    n = 0
    for m in CLOCK_RE.finditer(a):
        i, j = m.span()
        if out[i:j] == a[i:j]:
            continue
        mb = CLOCK_RE.fullmatch(bytes(out[i:j]))
        ta, tb = _clock_time(m), mb and _clock_time(mb)
        if ta is None or tb is None or not (lo <= ta <= hi and lo <= tb <= hi):
            continue
        out[i:j] = a[i:j]
        n += 1
    if n:
        for m in INSTANCE_RE.finditer(a):
            i, j = m.span()
            if out[i:j] != a[i:j] and INSTANCE_RE.fullmatch(bytes(out[i:j])):
                out[i:j] = a[i:j]
                n += 1
    return bytes(out), n


def accept_run_clock_lines(a, b, window):
    """accept_run_clock on each pair of log lines that differ (`b` is
    changed in place); returns how many dates were taken."""
    n = 0
    for k in range(min(len(a), len(b))):
        if a[k] != b[k] and len(a[k]) == len(b[k]):
            nb, c = accept_run_clock(a[k].encode("utf-8", "surrogateescape"),
                                     b[k].encode("utf-8", "surrogateescape"), window)
            if c:
                b[k] = nb.decode("utf-8", "surrogateescape")
                n += c
    return n


# A log larger than this is not read (a document that loops on errors under
# xelatex writes gigabytes before the timeout: TeX Live's luwiantype
# documentation, a LuaLaTeX document, wrote 16 GB in nine minutes, and
# reading it killed the run's memory scope). `read_log` streams a log and
# keeps each distinct line once (#2555): the traced xeCJK cases' 0.3 to
# 0.5 GB logs (#2540) take about 0.7 GB of Python for both. 1 GiB keeps
# those compared and a case well inside the PC's 10G scope (REVIEW-5 #2546
# asked for 256 MiB when a log was read whole).
MAX_LOG_BYTES = 1 << 30

# An engine whose log grows past this is stopped and its case marked
# "runaway log": no larger log is compared, so the rest is only disk (the
# 16-22 GB written to tmp/ before the timeout).
MAX_LOG_DISK_BYTES = MAX_LOG_BYTES
RUNAWAY = "runaway log"


def run_watched(cmd, logp, timeout, limit=None, poll=0.5, **kw):
    """Run `cmd` (subprocess.Popen keyword arguments in `kw`) like
    subprocess.run: its exit status, "timeout" when it runs past `timeout`
    seconds, or RUNAWAY when the file at `logp` grows past `limit` bytes
    (default MAX_LOG_DISK_BYTES). A stopped engine is killed with its
    process group."""
    limit = MAX_LOG_DISK_BYTES if limit is None else limit
    proc = subprocess.Popen(cmd, start_new_session=True, **kw)
    end = time.time() + timeout
    why = None
    while True:
        try:
            return proc.wait(timeout=poll)
        except subprocess.TimeoutExpired:
            pass
        try:
            if os.path.getsize(logp) > limit:
                why = RUNAWAY
        except OSError:
            pass
        if why is None and time.time() > end:
            why = "timeout"
        if why:
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except OSError:
                proc.kill()
            proc.wait()
            return why


def log_size_over(path, limit=None):
    """The size of the log at `path` when it is larger than `limit` (default
    MAX_LOG_BYTES), else None (also when there is no log): such a log is not
    read."""
    limit = MAX_LOG_BYTES if limit is None else limit
    if path is None or not os.path.exists(path):
        return None
    size = os.path.getsize(path)
    return size if size > limit else None


def read_log(logp, tmpdir, chunk=1 << 22, piece=1 << 20):
    """(first TeX error, normalised log lines) of the log at `logp`.

    The same lines as `X.normalise(<whole log>, tmpdir).split("\\n")`,
    read a chunk at a time: traced xeCJK logs run to 9 million lines, and
    the whole text plus its copies (decoded, rewritten, joined, masked,
    split) took this script past 7.7 GB (#2540). Each step of the
    normalisation is line-local, except the banner (line 1) and
    `ElapsedMask`, whose state carries from piece to piece. The log is
    split on b"\\n" only and each line decoded on its own, which gives the
    same strings as decoding the whole file (a "\\n" byte is never inside
    a UTF-8 sequence), so CR bytes and the final newline stay compared.
    `test_read_log_matches_whole_normalise` checks it against
    `X.normalise`.
    """
    xetex = os.path.join(tmpdir, ".bin", "xetex")
    bin_re = re.compile(re.escape(tmpdir) + r"/\.lockstep-bin-[0-9a-f]{12}/pdftex\b")
    bin_to = tmpdir + "/.lockstep-bin-<HASH>/pdftex"
    mask = LS.ElapsedMask()
    first_error = None
    out, batch, size = [], [], 0

    # a traced log repeats most of its lines (`{\relax}`, the same macro
    # expansions): each distinct line is kept once
    pool = {}

    def flush():
        out.extend(pool.setdefault(ln, ln) for ln in mask.text("\n".join(batch)).split("\n"))
        batch.clear()

    def add(raw):
        nonlocal first_error, size
        ln = raw.decode("utf-8", "surrogateescape")
        if first_error is None and ln.startswith("! "):
            first_error = ln
        ln = bin_re.sub(lambda m: bin_to, ln.replace(xetex, "<XETEX>")).replace(tmpdir, "<TMP>")
        if not out and not batch and ln.startswith("This is "):
            ln = "BANNER"
        batch.append(LS.DATE_RE.sub("<DATE>", ln))
        size += len(ln) + 1
        if size >= piece:
            flush()
            size = 0

    rest = b""
    if logp is not None and os.path.exists(logp):
        with open(logp, "rb") as f:
            while True:
                data = f.read(chunk)
                if not data:
                    break
                parts = (rest + data).split(b"\n")
                rest = parts.pop()
                for raw in parts:
                    add(raw)
    add(rest)
    if batch:
        flush()
    return first_error, out


def run_case(name, engines, fmts, tmp, timeout, src=None, keep=True):
    src = src or os.path.join(CASES, name + ".tex")
    meta = case_meta(src)
    res = {}
    secs = {}
    big = {}
    # the run's wall-clock window, for accept_run_clock (a second of slack
    # at each end: file times are whole seconds)
    t_start = int(time.time()) - 1
    for who in ("reference", "candidate"):
        d = os.path.join(tmp, name, who)
        stage(src, name, d)
        exe = link(engines[who], os.path.join(d, ".bin"), "xelatex")
        env = env_for(fmts[who])
        t = time.time()
        errp = os.path.join(d, ".stderr")
        logp = os.path.join(d, name + ".log")
        with open(errp, "wb") as err:
            code = None
            for traced in (False, True):
                code = run_watched([exe] + RUN_ARGS + [doc_arg(name, meta, traced)], logp, timeout,
                                   cwd=d, env=env, stdout=subprocess.DEVNULL, stderr=err)
                if not isinstance(code, int):
                    break
        # the first TeX error, and the normalised log (read a piece at a time);
        # a log over MAX_LOG_BYTES is not read
        big[who] = log_size_over(logp)
        first_error, log = read_log(None if big[who] else logp, d)
        # an engine's panic, for the report
        stderr = open(errp, encoding="utf-8", errors="replace").read()
        # a panic's location, its message and (with RUST_BACKTRACE) the frames
        el = stderr.split("\n")
        at = next((k for k, ln in enumerate(el) if "panicked" in ln), None)
        panic = [] if at is None else [ln for ln in el[at:at + 40] if ln.strip()][:40]
        # only the compared lines are kept (traced logs run to millions of lines)
        lines, _ = LS.split_accounting(log)
        del log
        res[who] = (code, lines, os.path.join(d, name + ".xdv"), first_error, panic)
        secs[who] = round(time.time() - t, 2)
    window = (t_start, int(time.time()) + 1)
    msgs = []
    (rc, a, rxdv, rerr, _), (cc, b, cxdv, cerr, cpanic) = res["reference"], res["candidate"]
    if rc != cc:
        msgs.append("exit status reference=%s candidate=%s" % (rc, cc))
    for who in ("reference", "candidate"):
        if big[who]:
            msgs.append("%s's log not compared: %d bytes (over %d)" % (who, big[who], MAX_LOG_BYTES))
    for who, c in (("reference", rc), ("candidate", cc)):
        if c == RUNAWAY:
            msgs.append("%s: runaway log, stopped past %d bytes" % (who, MAX_LOG_DISK_BYTES))
    notes = []  # shown, not failures: the oracle decides what a document does
    if rc != 0 and rerr:
        notes.append("reference's first error: %s" % rerr[:200])
    if cc != 0 and cerr:
        notes.append("candidate's first error: %s" % cerr[:200])
    if meta.get("reference_clean") and rerr:
        msgs.append("the reference has an error (a reference_clean case): %s" % rerr[:200])
    if cpanic:
        msgs.append("the candidate panicked: %s" % cpanic[0][:300])
        notes.extend("  " + ln[:300] for ln in cpanic[1:])
    unreadable = accept_unreadable_font_paths(a, b)
    if unreadable:
        notes.append("reference's font path unreadable (freed memory) at %d line(s): taken as equal"
                     % unreadable)
    clock = accept_run_clock_lines(a, b, window)
    if os.path.exists(rxdv) and os.path.exists(cxdv):
        with open(cxdv, "rb") as f:
            cdata, c = accept_run_clock(open(rxdv, "rb").read(), f.read(), window)
        if c:
            clock += c
            cxdv += ".clock"
            with open(cxdv, "wb") as f:
                f.write(cdata)
    if clock:
        notes.append("wall-clock date of the run (a file's time) at %d place(s): taken as equal"
                     % clock)
    if a != b:
        i = next((k for k in range(min(len(a), len(b))) if a[k] != b[k]),
                 min(len(a), len(b)))
        msgs.append("log differs at line %d of %d/%d" % (i + 1, len(a), len(b)))
        msgs.append("  reference: %s" % (a[i] if i < len(a) else "<EOF>")[:300])
        msgs.append("  candidate: %s" % (b[i] if i < len(b) else "<EOF>")[:300])
    x = X.compare_xdv(rxdv, cxdv)
    if x:
        msgs.append(x)
    # `[fonts]` precedence (PROPOSAL.md §4.5): fonts each XDV must or must not
    # load (file names in its define_native_font records), in both engines,
    # so the oracle confirms what the expectation says
    for who, xdv in (("reference", rxdv), ("candidate", cxdv)):
        data = open(xdv, "rb").read() if os.path.exists(xdv) else b""
        for f in meta.get("expect_fonts", []):
            if f.encode() not in data:
                msgs.append("%s: %s is not loaded (expected)" % (who, f))
        for f in meta.get("forbid_fonts", []):
            if f.encode() in data:
                msgs.append("%s: %s is loaded (the document's font should win)" % (who, f))
    info = {"case": name, "ok": not msgs, "messages": msgs, "notes": notes, "log_lines": len(a),
            "exit": [rc, cc], "reference_error": rerr, "seconds": [secs["reference"], secs["candidate"]],
            "trace": meta.get("trace", "full"), "firstline": bool(meta.get("firstline")),
            "xdv": os.path.exists(rxdv)}
    if not keep:
        shutil.rmtree(os.path.join(tmp, name), ignore_errors=True)
    return name, not msgs, msgs + notes, len(a), info


def say(text, stream=None):
    """Print one report line. The logs are read with `surrogateescape`, so
    a line quoted from one may hold bytes that are not UTF-8 (TeX Live's
    xetex writes some: `Requested font ... -> ` followed by freed memory);
    they are shown as `\\udcXX` escapes instead of stopping the run with
    UnicodeEncodeError (session F of lane PARITY-HUNT lost 207 documents'
    results so)."""
    stream = stream or sys.stdout
    enc = getattr(stream, "encoding", None) or "utf-8"
    stream.write(text.encode(enc, "backslashreplace").decode(enc) + "\n")


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--engine", required=True, help="candidate engine binary")
    ap.add_argument("--reference", default="xetex")
    ap.add_argument("--cases", nargs="*", default=["*"])
    ap.add_argument("--jobs", type=int, default=4)
    ap.add_argument("--timeout", type=float, default=900)
    ap.add_argument("--keep", action="store_true")
    ap.add_argument("--cases-dir", action="append",
                    help="take the cases from DIR (repeatable) instead of latex-cases/")
    ap.add_argument("--json", help="write every case's result here")
    a = ap.parse_args(argv)
    # the XDV comparison's own checks, before it is relied on
    X._self_test_normalise_xdv()
    X._self_test_font_files()
    if not X.check_reference(a.reference):
        print("reference %s is not %s" % (a.reference, X.PINNED_REFERENCE))
        return 2
    srcs = find_cases(a.cases_dir or [CASES])
    names = [n for n in sorted(srcs) if any(fnmatch.fnmatch(n, p) for p in a.cases)]
    tmp = tempfile.mkdtemp(prefix="xelatex-lockstep-")
    engines = {"reference": a.reference, "candidate": a.engine}
    fmts = {}
    logs = {}
    for who in ("reference", "candidate"):
        d = os.path.join(tmp, "fmt-" + who)
        os.makedirs(d)
        secs, code, log = build_format(engines[who], d)
        print("format (%s): exit %s, %.1f s" % (who, code, secs))
        if code != 0:
            print("the %s could not build xelatex.fmt" % who)
            return 1
        fmts[who] = d
        logs[who] = X.normalise(log, d).split("\n")
    # The format logs are expected to be equal, `\dump`'s "N strings of
    # total length L" included: changes/pool.ch gives the port TeX Live's
    # 1442 pool strings (tex.ch's i18n literals, ML\TeX's strings; #2527).
    # Any line that differs is shown.
    fa, fb = logs["reference"], logs["candidate"]
    fdiff = [(x, y) for x, y in zip(fa, fb) if x != y]
    say("format logs: %d lines, %d differ%s" % (
        len(fa), len(fdiff) + abs(len(fa) - len(fb)),
        "".join("\n  ref:  %s\n  cand: %s" % p for p in fdiff[:5])))
    ok = 0
    infos = []
    with ThreadPoolExecutor(max_workers=a.jobs) as ex:
        for name, good, msgs, n, info in ex.map(
                lambda n: run_case(n, engines, fmts, tmp, a.timeout, srcs[n], a.keep), names):
            ok += good
            infos.append(info)
            say("%s %s (%d log lines%s)" % ("PASS" if good else "FAIL", name, n,
                                             ", box dumps only" if info["trace"] == "boxes" else ""))
            for m in msgs:
                say("  " + m)
            sys.stdout.flush()
    print("%d cases, %d equal, %d differ" % (len(names), ok, len(names) - ok))
    if a.json:
        with open(a.json, "w") as f:
            json.dump({"engine": a.engine, "reference": a.reference, "format_log_lines": len(fa),
                       "format_log_differences": len(fdiff) + abs(len(fa) - len(fb)),
                       "cases": infos, "equal": ok, "total": len(names)}, f, indent=1)
    if a.keep:
        print("kept:", tmp)
    else:
        shutil.rmtree(tmp, ignore_errors=True)
    return 0 if ok == len(names) else 1


if __name__ == "__main__":
    sys.exit(main())
