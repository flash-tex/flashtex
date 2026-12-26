#!/usr/bin/env python3
"""L2-L5 benchmark and soundness test driver (P4-L2-L3, extended for P4-L5).

usage: incr_bench.py ENGINE SRCDIR DOC [--edit FILE] [--trials N] [--seed S]
                     [--verify] [--stop] [--kinds replace,insert,delete,...]
                     [--host-args "..."] [--region start|middle|end|any] [--out JSONL]

Copies SRCDIR to a work directory, starts `flashtex-host iserve` on DOC.tex,
settles it (compiles until nothing changes), then for each trial applies one
random edit to FILE (default DOC.tex), compiles, records the report and the
edited page's latency (the host's `edited`: the ship time of the first page the
first pass shipped whose frame changed), and with --verify runs the CLI engine
from scratch on the same inputs (the directory as it was before the compile,
with the edit) and compares the PDF, log, aux, out and toc byte for byte, and
the terminal. Then it reverts the edit and compiles (and verifies) again.

Multi-pass (DESIGN.md 5.5, P4-L5): a host compile runs further passes while
a pass changed a file it read (the .aux), up to 5, stopping on a repeated
state. The reference is the same rule applied to from-scratch runs: run the
CLI engine again while a run changed any file of the directory other than the
.pdf and .log, up to 5 runs, stopping when the files repeat a state an earlier
run started from. Only the final state is compared.

Edit kinds: replace, insert, delete (one letter of a prose word), sentence
(twelve words into a paragraph: reflows), and the structural kinds that
change the .aux/.toc: section (a new \\section before a paragraph), label (a
new \\label after a word), ref (a \\ref/\\pageref to an existing label), cite
(a \\cite of an existing \\bibitem), footnote (a new footnote), unlabel (an
existing \\label removed), unsection (an existing \\section removed).

Line and paragraph kinds (edits.py: they change how the source is cut, not what it says):
newline (a space inside a paragraph becomes a line break, or a line break between two prose
lines becomes a space), split (a space between two words becomes a blank line: one
paragraph becomes two), join (the blank line between two prose paragraphs becomes a
space: two paragraphs become one).
Meaning-changing context kinds (also edits.py; the document may then fail to compile, and the
incremental result must equal the from-scratch failure): math_par (a blank line inside inline
math), verbatim_blank (an extra blank line inside a verbatim environment), cell_blank (a blank
line inside a tabular cell).
"""
import argparse
import concurrent.futures
import json
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile
import time

BASE = os.environ.get('INCR_BENCH_DIR', '/tmp/incr-bench')

ap = argparse.ArgumentParser()
ap.add_argument('engine')
ap.add_argument('srcdir')
ap.add_argument('doc')
ap.add_argument('--edit')
ap.add_argument('--trials', type=int, default=10)
ap.add_argument('--seed', type=int, default=1)
ap.add_argument('--verify', action='store_true')
ap.add_argument('--stop', action='store_true', help='compile with stop at the edited page, then finish')
ap.add_argument('--kinds', default='replace,insert,delete')
ap.add_argument('--region', default='any')
ap.add_argument('--host-args', default='')
ap.add_argument('--out')
ap.add_argument('--first-line', help='the first line instead of DOC.tex, with -jobname=DOC, for the host and '
                                      'the scratch runs alike (a chapter focus: '
                                      r'"\\AtBeginDocument{\\includeonly{ch03}}\\input main.tex")')
ap.add_argument('--window', type=int, default=0, help='after the first edit, pick positions within this many bytes of it')
ap.add_argument('--keep', action='store_true')
ap.add_argument('--quiet', action='store_true')
ap.add_argument('--any-letter', action='store_true', help='with few prose positions, edit any letter of the body')
ap.add_argument('--no-revert', action='store_true', help='keep each edit (the next edits build on it)')
ap.add_argument('--toggle-files', default='',
                help='comma-separated names: before half the edits, one of these files is created (or deleted, if '
                     'it exists) in the work directory, and put back as it was before the revert; the reference '
                     'starts from the same directory (#1502: a later lookup whose answer changed)')
ap.add_argument('--interleave', action='store_true',
                help='interrupt each edit\'s compile (pass 1 or 2, after 1-4 pages) with a second edit, '
                     'which is then compiled and verified; with --toggle-files, half of the interrupted '
                     'compiles get no second edit but a file created or deleted, and the next compile '
                     'continues the stopped run (#1514)')
ap.add_argument('--cold', action='store_true',
                help='with --interleave: the first edit also adds a comment line to the preamble, so that its '
                     'compile runs from the format (the one interrupted, in pass 1); the second edit keeps it '
                     '(a restart from the stopped run\'s S0) or reverts both (from the format again)')
ap.add_argument('--first-open', action='store_true',
                help='with --interleave: before each interrupted edit, the files the compiles wrote (.aux, .toc, '
                     '.out, the PDF, ...) are removed, as on a document\'s first open, so that the compile runs '
                     'from the format with no .aux and is interrupted in its first pass (lane COLD-OPEN: the '
                     '.aux point at \\document\'s start, a keystroke during the initial compile)')
a = ap.parse_args()
import edits  # noqa: E402
try:
    kinds = edits.parse_kinds(a.kinds)
except ValueError as e:
    ap.error(str(e))

import signal  # noqa: E402
# a time limit on the whole session (the host dies with its stdin)
signal.alarm(int(os.environ.get('INCR_BENCH_TIMEOUT', '5400')))
E = f'{BASE}/{a.engine}'
FMT = f'{BASE}/fmt-{a.engine}'
CLOCK = '1700000000.250000'
env = dict(os.environ, SOURCE_DATE_EPOCH='1700000000', FORCE_SOURCE_DATE='1',
           FLASHTEX_POOL=f'{E}/pdftex.pool', FLASHTEX_FORMATS=FMT, FLASHTEX_PIN_CLOCK=CLOCK, TZ='UTC')
work = tempfile.mkdtemp(prefix=f'incr-{a.doc}.', dir=BASE)
for n in os.listdir(a.srcdir):
    p = os.path.join(a.srcdir, n)
    if os.path.isfile(p):
        shutil.copy(p, work)
editfile = a.edit or f'{a.doc}.tex'
# (`--first-open`: what the document's directory holds before any compile)
source_files = set(os.listdir(work))
cmdline = ['-fmt=pdflatex', '-interaction=batchmode'] + (
    [f'-jobname={a.doc}', a.first_line] if a.first_line else [f'{a.doc}.tex'])
prof = os.environ.get('PROFILE_OUT')
pre = ['samply', 'record', '-s', '--unstable-presymbolicate', '-r', '4000', '-o', prof] if prof else []
host = subprocess.Popen(pre + [f'{E}/flashtex-host', 'iserve'] + a.host_args.split() + ['--'] + cmdline,
                        cwd=work, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                        stderr=sys.stderr if not a.quiet else open(a.out + '.host-stderr', 'a'),
                        text=True, bufsize=1)


# INCR_BENCH_REF_JOBS=N (default 1): with --verify, the from-scratch references run N at a time
# beside the host (sweeps.py sets it). A reference depends only on what the compile it checks
# started from and wrote (taken when that compile ends: `compare_start`), so the comparisons are the
# same; the host goes on to its next compile meanwhile, and each record is written, in order, when
# its reference is done. The references are most of a verified run's time: a cold compile of a beamer
# fixture in BOX-MEMO's verify mode runs the full verifier (BOX-MEMO.md §7) on every call it replays,
# 1289 for beamer-polish (16 s against 0.8 s; #2145), and sound-a has two a trial.
REF_JOBS = max(1, int(os.environ.get('INCR_BENCH_REF_JOBS', '1')))
POOL = concurrent.futures.ThreadPoolExecutor(REF_JOBS) if REF_JOBS > 1 and a.verify else None
PENDING = []  # (reference future or None, finish) per compile, in order


def cancel_refs():
    if POOL is not None:
        POOL.shutdown(wait=False, cancel_futures=True)


def cmd(c):
    host.stdin.write(c + '\n')
    host.stdin.flush()
    line = host.stdout.readline()
    if not line:
        cancel_refs()
        raise SystemExit(f'host died on {c}')
    d = json.loads(line)
    if 'error' in d:
        cancel_refs()
        raise SystemExit(f'host error on {c}: {d["error"]}')
    return d


def snapshot(d):
    out = {}
    for n in os.listdir(d):
        p = os.path.join(d, n)
        if os.path.isfile(p):
            with open(p, 'rb') as f:
                out[n] = f.read()
    return out


def frames():
    return [p[0] for p in cmd('pages')['pages']]


def log(msg):
    if not a.quiet:
        print(msg, file=sys.stderr, flush=True)


# settle
t = time.time()
modes = []
for i in range(6):
    r = cmd('compile')
    modes.append(r['mode'] + (f'x{r.get("passes")}' if r.get('passes', 1) > 1 else ''))
    if r['mode'] == 'unchanged':
        break
log(f'settled: {modes} in {time.time()-t:.1f}s, {r["pages"]} pages')
base_frames = frames()

src = open(os.path.join(work, editfile), 'rb').read()
rng = random.Random(a.seed)


def prose_positions(src):
    """Letters inside prose words (not commands, not math) of the body."""
    cands = []
    body_start = src.find(b'\\begin{document}')
    for m in re.finditer(rb'[^\n]*\n', src):
        line = m.group(0)
        ls = m.start()
        if ls < body_start or not line[:1].isalpha():
            continue
        dollars = 0
        in_cmd = False
        for k, c in enumerate(line):
            ch = chr(c)
            if ch == '$':
                dollars += 1
            if ch == '\\':
                in_cmd = True
                continue
            if in_cmd and not ch.isalpha():
                in_cmd = False
            if in_cmd or dollars % 2 == 1 or ch == '{' or ch == '}':
                continue
            if ch.isalpha() and ch.islower() and k > 0 and (chr(line[k - 1]).isalpha() or line[k - 1] == 32):
                cands.append(ls + k)
    if a.any_letter and len(cands) < 50:
        bs = max(body_start, 0)
        end = src.rfind(b'\\end{document}')
        end = end if end > bs else len(src)
        cands = [k for k in range(bs, end) if 97 <= src[k] <= 122]
    return cands


cands = prose_positions(src)
if a.region != 'any':
    n = len(cands)
    third = {'start': (0, n // 10), 'middle': (n * 45 // 100, n * 55 // 100), 'end': (n * 9 // 10, n)}[a.region]
    cands = cands[third[0]:third[1]]
results = []
out = open(a.out, 'a') if a.out else None

# DESIGN.md 5.5: the reference is from-scratch runs repeated like the host's passes
MAX_PASSES = 5
# pdfTeX's last words after a fatal error (pdftex.web §1513)
FATAL = b' ==> Fatal error occurred, no output PDF file produced!'


def fatal_log(path):
    """Whether the run that wrote the log at `path` stopped on a fatal error."""
    try:
        with open(path, 'rb') as f:
            return FATAL in f.read()
    except OSError:
        return False


SKIP = ('.pdf', '.log', '.synctex', '.synctex.gz', '.fls')


def state(d):
    return tuple(sorted((n, open(os.path.join(d, n), 'rb').read()) for n in os.listdir(d)
                        if os.path.isfile(os.path.join(d, n)) and not n.endswith(SKIP)))


def ref_times(pre):
    """The modification times the reference gives its copies of `pre`'s files, taken now (after
    the host's compile, before the next): the compile saw them (`\\pdffilemoddate`, genlookup.py's
    `mtime` probe), and a fresh copy's crossed a second now and then, a difference of the reference."""
    times = {}
    for n, b in pre.items():
        w = os.path.join(work, n)
        if n != editfile and os.path.isfile(w) and open(w, 'rb').read() == b:
            st = os.stat(w)
            times[n] = (st.st_atime_ns, st.st_mtime_ns)
    return times


def run_cli(pre, content, tag, times):
    d = tempfile.mkdtemp(prefix=f'scr-{tag}.', dir=BASE)
    for n, b in pre.items():
        with open(os.path.join(d, n), 'wb') as f:
            f.write(b)
        if n in times:
            os.utime(os.path.join(d, n), ns=times[n])
    with open(os.path.join(d, editfile), 'wb') as f:
        f.write(content)
    e2 = dict(env, FLASHTEX_PREVIEW='1')
    seen = []
    runs = 0
    while True:
        before = state(d)
        seen.append(before)
        # argv[0] is the bare program name, as the host runs the engine: a pdfTeX warning
        # prints it ("pdfTeX warning: pdftex (file x.pdf): PDF inclusion: ..."), and with the full
        # path the warning line, and its wrapping, differed from the incremental run's
        p = subprocess.run(['pdftex'] + cmdline, executable=f'{E}/pdftex', cwd=d, env=e2,
                           stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=900)
        runs += 1
        after = state(d)
        # (a run that stopped on a fatal error ends the chain, as it ends the host's compile, #2815;
        # in batchmode the terminal is silent, so the log says so)
        if runs >= MAX_PASSES or after in seen or fatal_log(os.path.join(d, f'{a.doc}.log')):
            break
    res = snapshot(d)
    res['<stdout>'] = p.stdout
    res['<status>'] = p.returncode
    res['<runs>'] = runs
    shutil.rmtree(d)
    return res


sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '../parity'))
from capture import split_accounting  # noqa: E402
ACCT = []
REFRUNS = {}

def drain(block=False, keep=0):
    """Finish the compiles whose references are done, in order; with `block`, wait until at most
    `keep` are left."""
    while PENDING and (block and len(PENDING) > keep or PENDING[0][0] is None or PENDING[0][0].done()):
        PENDING.pop(0)[1]()


def compare_start(tag, pre, content, status=None):
    """What the comparison needs from the host, taken now (and the compile's exit status); the
    reference, started."""
    if not a.verify:
        return None
    got = snapshot(work)
    got['<status>'] = status
    term = cmd('terminal')['terminal'].encode('utf-8', 'surrogateescape')
    times = ref_times(pre)
    if POOL is None:
        fut = concurrent.futures.Future()
        fut.set_result(run_cli(pre, content, tag, times))
    else:
        fut = POOL.submit(run_cli, pre, content, tag, times)
    return got, term, fut


def compare(tag, started, after_interrupt=False):
    """What differs from the reference. After an interrupted compile (`after_interrupt`) the reference
    starts from the directory before it, so it lacks what that compile's complete passes wrote. A run
    that stops on a fatal error before it opens its outputs (a package that is not installed) leaves
    those as they are, as pdfTeX does; a PDF among them is still to be a whole one, not the
    stopped pass's part."""
    if started is None:
        return None
    got, term, fut = started
    ref = fut.result()
    REFRUNS[tag] = ref['<runs>']
    left = after_interrupt and FATAL in (ref.get(f'{a.doc}.log') or b'')
    bad = []
    # (and kpathsea's missfont.log: a line for each mktex script that made nothing, in every
    # pass, which a run from a checkpoint notes too; not the other .log files, which `SKIP` leaves)
    for ext in ('pdf', 'log', 'aux', 'out', 'toc', 'missfont'):
        n = 'missfont.log' if ext == 'missfont' else f'{a.doc}.{ext}'
        if n in ref or n in got:
            if left and n not in ref and (ext != 'pdf' or got[n].rstrip().endswith(b'%%EOF')):
                continue
            if ref.get(n) != got.get(n):
                if ext == 'log' and got.get(n) is not None and ref.get(n) is not None:
                    # DESIGN §1.1 P-T1 ruling N2: end-of-run capacity and
                    # output-size accounting is reported, not gated
                    sg, ag = split_accounting(got[n].decode('latin-1'))
                    sr, ar = split_accounting(ref[n].decode('latin-1'))
                    if sg == sr:
                        ACCT.append(tag)
                        continue
                bad.append(f'{n} ({len(got.get(n) or b"")} vs {len(ref.get(n) or b"")} bytes)')
                os.makedirs(BASE + '/mm', exist_ok=True)
                safe = tag.replace(':', '_').replace('@', '_')
                for k, v in (('got', got.get(n)), ('ref', ref.get(n))):
                    if v is not None:
                        open(f'{BASE}/mm/{a.doc}.{safe}.{k}.{ext}', 'wb').write(v)
    if term.decode('utf-8', 'replace') != ref['<stdout>'].decode('utf-8', 'replace'):
        bad.append('terminal')
    # the exit status: pdfTeX's `history` at the end (an error since the restart, or one the kept
    # pages of an old run issued, #2821)
    if got.get('<status>') is not None and got['<status>'] != ref['<status>']:
        bad.append(f'status ({got["<status>"]} vs {ref["<status>"]})')
    return bad


def one(content, tag, interrupt=None, pre=None):
    """Write `content`, compile and verify. With `interrupt=(pass, pages)`
    the compile is preempted there (a newer edit arrives): a compile that
    stopped is not verified. `pre`: the directory the reference starts
    from (after an interrupted compile: as the last complete one left it,
    the files the interrupted run was rewriting being its inputs as read)."""
    after_interrupt = pre is not None
    pre = pre if pre is not None else snapshot(work)
    with open(os.path.join(work, editfile), 'wb') as f:
        f.write(content)
    old_frames = frames()
    t0 = time.time()
    if interrupt:
        r = cmd(f'compile-interrupt {interrupt[0]} {interrupt[1]}')
    elif a.stop:
        r = cmd('compile 1000000')
    else:
        r = cmd('compile')
    wall = time.time() - t0
    if r.get('paused'):
        rec = dict(tag=tag, mode=r['mode'], interrupted=True, interrupt=interrupt, mismatch=None,
                   pass_modes=r.get('pass_modes'), pages=r['pages'], restart_pages=r['restart_pages'],
                   edited_page_s=None, edited_page_cpu=None, converged_at=None, passes=r.get('passes'),
                   provisional=r.get('provisional'))

        def finish_paused():
            results.append(rec)
            if out:
                out.write(json.dumps(rec) + '\n')
                out.flush()
            log(f'{tag}: interrupted in pass {interrupt[0]} after {interrupt[1]} pages ({r.get("pass_modes")})')
        PENDING.append((None, finish_paused))
        drain()
        return r
    new_frames = frames()
    changed_pages = sum(1 for x, y in zip(old_frames, new_frames) if x != y) + abs(len(old_frames) - len(new_frames))
    first = next((i + 1 for i, (x, y) in enumerate(zip(old_frames, new_frames)) if x != y),
                 None if len(old_frames) == len(new_frames) else min(len(old_frames), len(new_frames)) + 1)
    ed = r.get('edited')
    if ed is not None:
        edited_page, edited_s, edited_cpu = ed
    else:
        # (an engine before P4-L5: the ship time of the first changed page)
        pt = dict((x[0], x[1]) for x in r['page_times'])
        pc = dict((x[0], x[2]) for x in r['page_times'])
        edited_page = first
        edited_s = pt.get(first) if first else None
        edited_cpu = pc.get(first) if first else None
    started = compare_start(tag, pre, content, r.get('status'))

    def finish():
        """The record and the log line, once the reference is done."""
        bad = compare(tag, started, after_interrupt)
        rec = dict(tag=tag, mode=r['mode'], restart_pages=r['restart_pages'], converged_at=r['converged_at'],
                   rerun_pages=r['rerun_pages'], pages=r['pages'], first_changed=first, edited_page=edited_page,
                   edited_page_s=edited_s, edited_page_cpu=edited_cpu,
                   restore_s=r['restore_s'], find_s=r['find_s'], key_s=r.get('key_s'), changes_s=r.get('changes_s'), total_s=r['total_s'], wall=wall, tests=r['tests'],
                   test_s=r['test_s'], log_bytes=r['log_bytes'], checkpoints=r['checkpoints'],
                   diffs=r['diffs'][:3], mismatch=bad, cold_reason=r['cold_reason'],
                   accounting_only=tag in ACCT, changed_pages=changed_pages,
                   passes=r.get('passes', 1), pass_modes=r.get('pass_modes'), pass_s=r.get('pass_s'),
                   provisional=r.get('provisional'),
                   oscillation=r.get('oscillation'), ref_runs=REFRUNS.get(tag),
                   restart_mid_page=r.get('restart_mid_page'), restart_gap=r.get('restart_gap'),
                   restart_preamble=r.get('restart_preamble'), restart_midline=r.get('restart_midline'), revalidated=r.get('revalidated'),
                   preamble_patched=r.get('preamble_patched'),
                   l5=r.get('l5'), rs_events=r.get('rs_events'), ck_stats=r.get('ck_stats'))
        results.append(rec)
        if out:
            out.write(json.dumps(rec) + '\n')
            out.flush()
        ms = lambda x: 'None' if x is None else f'{1000*x:.1f}'
        log(f'{tag}: {r["mode"]} restart@{r["restart_pages"]}{"m" if r.get("restart_mid_page") else ""}/gap{r.get("restart_gap")} conv@{r["converged_at"]} rerun={r["rerun_pages"]} '
            f'edited={edited_page}:{ms(edited_s)}ms cpu={ms(edited_cpu)} first={first} total={ms(r["total_s"])}ms restore={ms(r["restore_s"])} '
            f'find={ms(r["find_s"])}(key {ms(r.get("key_s"))}) tests={r["tests"]}/{ms(r["test_s"])} logs={r["log_bytes"]>>20}MB '
            f'passes={r.get("pass_modes")} ref_runs={REFRUNS.get(tag)} '
            f'{"OK" if bad == [] else ("MISMATCH " + str(bad)) if bad else ""}'
            + (f' diff={r["diffs"][:1]}' if r['diffs'] and r['converged_at'] is None else ''))

    PENDING.append((started[2] if started else None, finish))
    drain()
    # at most two compiles a reference ahead (a host that ends early leaves little behind)
    drain(block=True, keep=2 * REF_JOBS)
    return r


TOGGLE = [n for n in a.toggle_files.split(',') if n]


def toggle(name):
    """Create `name` in the work directory, or delete it if it is there."""
    if not name:
        return
    p = os.path.join(work, name)
    if os.path.exists(p):
        os.unlink(p)
    else:
        with open(p, 'w') as f:
            f.write(f'Probe file {name} is here.\n')


def toggle_one(i):
    """Before half the edits (`--toggle-files`), toggle one of the files; its name."""
    if not TOGGLE or rng.random() < 0.5:
        return None
    name = rng.choice(TOGGLE)
    toggle(name)
    return name


def paragraph_starts(src):
    body = src.find(b'\\begin{document}')
    end = src.rfind(b'\\end{document}')
    return [m.start() + 1 for m in re.finditer(rb'\n\n(?=[A-Z])', src) if body < m.start() < end]


def word_end(src, p):
    while p < len(src) and chr(src[p]).isalpha():
        p += 1
    return p


def structural(kind, src, p, i):
    """A structural edit near position p (None if the document has nothing
    to apply it to)."""
    if kind == 'section':
        starts = paragraph_starts(src)
        if not starts:
            return None
        q = min(starts, key=lambda s: abs(s - p))
        return src[:q] + f'\\section{{Inserted {i}}}\\label{{sec:ins{i}}}\n\n'.encode() + src[q:]
    if kind == 'label':
        q = word_end(src, p)
        return src[:q] + f'\\label{{lab:new{i}}}'.encode() + src[q:]
    if kind == 'footnote':
        q = word_end(src, p)
        return src[:q] + f'\\footnote{{An inserted note {i}.}}'.encode() + src[q:]
    if kind == 'ref':
        labs = re.findall(rb'\\label\{([^}]*)\}', src)
        if not labs:
            return None
        lab = rng.choice(labs).decode()
        q = word_end(src, p)
        how = rng.choice(['ref', 'pageref'])
        return src[:q] + f' (see \\{how}{{{lab}}})'.encode() + src[q:]
    if kind == 'cite':
        keys = re.findall(rb'\\bibitem\{([^}]*)\}', src)
        if not keys:
            return None
        q = word_end(src, p)
        return src[:q] + f'~\\cite{{{rng.choice(keys).decode()}}}'.encode() + src[q:]
    if kind == 'unlabel':
        ms = [m for m in re.finditer(rb'\\label\{[^}]*\}', src)]
        if not ms:
            return None
        m = min(ms, key=lambda m: abs(m.start() - p))
        return src[:m.start()] + src[m.end():]
    if kind in edits.LINE_KINDS + edits.CONTEXT_KINDS + edits.PREAMBLE_KINDS:
        return getattr(edits, kind)(src, p)
    if kind == 'unsection':
        ms = [m for m in re.finditer(rb'\\section\{[^}\n]*\}', src)]
        if not ms:
            return None
        m = min(ms, key=lambda m: abs(m.start() - p))
        return src[:m.start()] + src[m.end():]
    return None


anchor = None
for i in range(a.trials):
    if not cands:
        break
    if a.window and anchor is not None:
        near = [c for c in cands if abs(c - anchor) <= a.window]
        p = rng.choice(near)
    else:
        p = rng.choice(cands)
        anchor = p
    kind = rng.choice(kinds)
    if kind == 'replace':
        c = src[p]
        nc = rng.choice([x for x in b'abcdefghijklmnopqrstuvwxyz' if x != c])
        new = src[:p] + bytes([nc]) + src[p + 1:]
    elif kind == 'sentence':
        # a reflowing edit: a dozen words into the paragraph
        new = src[:p] + b' lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor' + src[p:]
    elif kind == 'insert':
        new = src[:p] + bytes([rng.choice(b'abcdefghijklmnopqrstuvwxyz')]) + src[p:]
    elif kind == 'delete':
        new = src[:p] + src[p + 1:]
    else:
        new = structural(kind, src, p, i)
        if new is None:
            continue
    toggled = toggle_one(i)
    if a.interleave:
        if a.first_open:
            # (a first open: none of the compiles' files; the reference
            # starts without them too)
            for n in os.listdir(work):
                if n not in source_files and os.path.isfile(os.path.join(work, n)):
                    os.unlink(os.path.join(work, n))
        pre_c = snapshot(work)
        at = (rng.choice([1, 1, 2]) if not a.first_open else 1, rng.randint(1, 4))
        shift = 0
        if a.cold:
            # (a preamble edit: the compile of this edit is from the format)
            bd = new.find(b'\\begin{document}')
            if 0 < bd < p:
                mark = b'%% cold %d\n' % i
                new = new[:bd] + mark + new[bd:]
                shift = len(mark)
                at = (1, at[1])
        r1 = one(new, f'{i}:{kind}@{p}' + ('+preamble' if shift else ''), interrupt=at)
        if r1.get('paused') and TOGGLE and rng.random() < 0.5:
            # (#1514) no second edit: a file appears or goes while the
            # compile is stopped, and the next compile continues the stopped
            # run; the reference starts from the directory as the last
            # complete compile left it, with that file as it is now
            name = rng.choice(TOGGLE)
            toggle(name)
            pre_t = dict(pre_c)
            if os.path.exists(os.path.join(work, name)):
                pre_t[name] = open(os.path.join(work, name), 'rb').read()
            else:
                pre_t.pop(name, None)
            one(new, f'{i}:toggle-after-interrupt+{name}', pre=pre_t)
            toggle(name)
            toggle(toggled)
            one(src, f'{i}:revert')
        elif r1.get('paused'):
            # the second edit: the revert, or one more letter near the first
            if rng.random() < 0.5:
                one(src, f'{i}:revert-after-interrupt', pre=pre_c)
            else:
                q = min(len(new) - 1, p + shift + rng.randint(-40, 40))
                second = new[:q] + bytes([rng.choice(b'abcdefghijklmnopqrstuvwxyz')]) + new[q:]
                one(second, f'{i}:second-after-interrupt', pre=pre_c)
                one(src, f'{i}:revert')
        else:
            toggle(toggled)
            one(src, f'{i}:revert')
        continue
    one(new, f'{i}:{kind}@{p}' + (f'+{toggled}' if toggled else ''))
    if a.no_revert:
        src = new
        cands = prose_positions(src)
    else:
        toggle(toggled)
        one(src, f'{i}:revert')

host.stdin.write('quit\n')
host.stdin.flush()
host.wait()
drain(block=True)
if POOL is not None:
    POOL.shutdown()
ok = sum(1 for r in results if r['mismatch'] == [])
bad = sum(1 for r in results if r['mismatch'])
interrupted = sum(1 for r in results if r.get('interrupted'))
print(json.dumps(dict(doc=a.doc, compiles=len(results), verified_ok=ok, mismatches=bad, interrupted=interrupted,
                      converged=sum(1 for r in results if r['converged_at']),
                      multipass=sum(1 for r in results if (r.get('passes') or 1) > 1),
                      ref_multirun=sum(1 for r in results if (r.get('ref_runs') or 1) > 1),
                      accounting_only=sum(1 for r in results if r.get('accounting_only')),
                      modes={m: sum(1 for r in results if r['mode'] == m) for m in set(r['mode'] for r in results)})))
msg = edits.zero_trials_error(len(results), a.kinds)
if msg:
    sys.stderr.write('incr_bench: ' + msg + '\n')
    sys.exit(2)
if not a.keep:
    shutil.rmtree(work)
