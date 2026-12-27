#!/usr/bin/env python3
"""Unicode mode's benchmark and soundness driver (lane XETEX-INCR;
docs/design/xetex/INCREMENTAL.md): `flashtex-host-unicode` over its socket,
as the app drives it.

usage: unicode.py HOST SRC [--doc main] [--trials N] [--seed S]
                  [--kinds replace,insert,delete,...] [--verify] [--keys N]
                  [--at end|mid|FRAC] [--out JSONL] [--keep]

Copies SRC (a directory, or one .tex file, which becomes DOC.tex) to a work
directory, starts HOST (`flashtex-host-unicode`, its
compiles in its own process by default) and compiles DOC.tex once (cold).

* `--keys N`: N keystrokes, each one letter typed at the same place (`--at`:
  before `\\end{document}`, the middle of the body, or a fraction of it), as
  a user types: `x`, or the characters of `--key-text` in turn (a CJK or
  Arabic letter, as an input method commits it).
* `--trials N`: N random edits of `--kinds` at prose positions (tools/incr-bench
  edits.py's kinds, as `incr_bench.py` makes them), each followed by its
  revert. A non-ASCII letter of a line that starts with one (CJK, Arabic,
  Hebrew, Greek, Cyrillic prose) is a position too, replaced, deleted or
  preceded by a letter of its script as a whole character.

`--app`: each compile asks as the app does (`incremental`: the host sends
only the pages that changed); the edited page is then the first one sent.
With the host's convergence notes (`--host-env
FLASHTEX_UNICODE_CONV_DEBUG=1`) each compile's line has `restart` (the page
its run went on after), `jumped` (the page it converged at, or null) and
`typeset` (the pages it typeset: from the restart to the jump, else to the
end).

Every compile is timed on the client: the first page received, the edited
page (the first page whose `PAGE` frame differs from the previous compile's
page of the same index; the last page when none differs) and `DONE`; and the
host's instructions retired over the compile (`proc_pid_rusage`: the host
process, its engine thread included; a child process's are not counted).

`--verify`: each compile is compared with a compile from scratch of the same
directory by a second host whose runs are processes of their own
(`FLASHTEX_UNICODE_INPROCESS=0`, no spares): every file the compiles leave
in the output directory (PDF, log, aux, toc, ...) byte for byte, and every
frame the host sent but `STARTED` and `DONE`'s timings (fonts, images,
forms, pages, diagnostics), in order, each source span as the file and
line it names (a resident engine may number them otherwise). Both hosts pin the clock
(`FLASHTEX_PIN_CLOCK`). As the app lays a project out, the sources are in
`DIR/src` and the output in `DIR/out`; the reference's DIR is another of
the same length, and its path is read as the measured one's in what it
wrote (the logs name it). A mismatch's files go to BASE/mm/.

`--callgrind DIR` (Linux, where `proc_pid_rusage` is not; GitHub's runners
cannot count with `perf`): the measured host runs under valgrind's
callgrind, its counts zeroed before each compile and dumped at its `DONE`
(`callgrind_control`), so `instructions_m` is the host process's, all its
threads, over the compile. The wall times are then callgrind's, not the
host's.

`--reopen`: after the edits, the measured host ends and a new one compiles
the document once more, from the output directory the session left (its
`.aux`), as a host started for a reopened document does (DESIGN.md §1.2:
no host kept warm in advance). With `--callgrind` its instructions count
from the new host's start.

Prints one JSON line per compile (and to --out), then a summary line.
"""
import argparse
import ctypes
import hashlib
import json
import os
import random
import re
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import edits  # noqa: E402

ap = argparse.ArgumentParser()
ap.add_argument('host')
ap.add_argument('srcdir')
ap.add_argument('--doc', default='main')
ap.add_argument('--trials', type=int, default=0)
ap.add_argument('--keys', type=int, default=0)
ap.add_argument('--key-text', default='x',
                help='the characters --keys types, in turn (a CJK or Arabic letter: as an input method '
                     'commits it)')
ap.add_argument('--at', default='end', help='end, mid, a fraction of the body, or a marker word in the text')
ap.add_argument('--seed', type=int, default=1)
ap.add_argument('--format', default='xelatex',
                help='the format to ask for: pdflatex drives the pdfTeX host (flashtex-host) the same way, for a comparison')
ap.add_argument('--kinds', default='replace,insert,delete')
ap.add_argument('--verify', action='store_true')
ap.add_argument('--out')
ap.add_argument('--keep', action='store_true')
ap.add_argument('--clock', default='1760000000.5')
ap.add_argument('--host-env', action='append', default=[], help='K=V for the measured host')
ap.add_argument('--interleave', action='store_true',
                help='with --trials: each edit\'s compile is cancelled 0-15 ms after it is sent, a second '
                     'edit saved in between (as an editor saves while the host reads); the second edit is '
                     'then compiled and verified (the classic sweep D: incr_bench.py --interleave)')
ap.add_argument('--callgrind', metavar='DIR', help='count the measured host\'s instructions under callgrind')
ap.add_argument('--callgrind-keep', action='store_true',
                help='keep each compile\'s callgrind dumps (their paths in `cg_dumps`) for callgrind_annotate')
ap.add_argument('--reopen', action='store_true', help='then a new host compiles the document once more')
ap.add_argument('--app', action='store_true',
                help='ask as the app does (`incremental`: the host sends only the pages that changed); '
                     'the edited page is then the first page sent, and `sent` counts the pages sent')
ap.add_argument('--no-s0-wait', action='store_true',
                help='with an S0 cache: the next compile does not wait for the S0 save a compile asked for '
                     '(the first keystroke right after a cold compile, as a user types it)')
a = ap.parse_args()

PAGE, FONT, IMAGE, FORM, DIAG, DONE, STARTED, TOOL, SOURCES = 0x45, 0x43, 0x44, 0x46, 0x48, 0x49, 0x42, 0x4C, 0x47

_libproc = ctypes.CDLL('/usr/lib/libproc.dylib') if sys.platform == 'darwin' else None


class _RU(ctypes.Structure):
    _fields_ = [('uuid', ctypes.c_uint8 * 16)] + [('f%d' % k, ctypes.c_uint64) for k in range(40)]


def instructions(pid):
    """rusage_info_v4's ri_instructions (macOS), or None."""
    if _libproc is None:
        return None
    r = _RU()
    if _libproc.proc_pid_rusage(pid, 4, ctypes.byref(r)) != 0:
        return None
    return r.f29  # ri_instructions


def footprint(pid):
    """(phys_footprint, lifetime max phys_footprint) in MB (macOS), or None."""
    if _libproc is None:
        return None
    r = _RU()
    if _libproc.proc_pid_rusage(pid, 4, ctypes.byref(r)) != 0:
        return None
    return round(r.f7 / 2**20, 1), round(r.f28 / 2**20, 1)


def write_frame(s, k, body):
    b = body.encode() if isinstance(body, str) else body
    s.sendall(struct.pack('<IB', len(b) + 1, k) + b)


def read_frame(f):
    h = f.read(5)
    if len(h) < 5:
        return None
    n, k = struct.unpack('<IB', h)
    return k, f.read(n - 1)


class Callgrind:
    """A host under callgrind: its instructions between `begin` and `end`,
    and up to each page. callgrind dumps its counts (and zeroes them) after
    every call of the engine's `flashtex_page_sent` (`--dump-after`: the
    page's frame is written, on the engine's own thread), so the count up
    to the k-th page a compile sends is the sum of its first k dumps;
    `end` dumps the rest (`callgrind_control -d`)."""

    def __init__(self, out_dir, tag):
        os.makedirs(out_dir, exist_ok=True)
        self.base = os.path.join(os.path.abspath(out_dir), 'cg-%d-%s' % (os.getpid(), tag))
        self.pid = None
        self.keep = a.callgrind_keep
        self.kept = []
        self.seen = set()

    def argv(self):
        return ['valgrind', '--tool=callgrind', '--callgrind-out-file=' + self.base,
                '--dump-instr=no', '--compress-strings=no', '--dump-after=flashtex_page_sent',
                # (valgrind runs one thread at a time; without a fair lock a
                # busy thread -- the engine's S0 save -- keeps it, and the
                # connection's thread cannot even pass on the next request)
                '--fair-sched=yes']

    def ctl(self, *args):
        subprocess.run(['callgrind_control'] + list(args) + [str(self.pid)], check=True,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=600)

    def begin(self):
        """From now (the counts zeroed; earlier dumps dropped)."""
        self._take()
        self.ctl('-z')
        self.kept = []

    def from_start(self):
        """From the process's start (nothing zeroed)."""
        self.kept = []

    def end(self):
        """[the count in each dump since `begin`], the last one taken now."""
        self.ctl('-d')
        return self._take()

    def _take(self):
        new = sorted((d for d in self._dumps() if d not in self.seen), key=self._num)
        counts = []
        for d in new:
            self.seen.add(d)
            # (a dump file gives its count twice, as `summary:` in its
            # header and `totals:` at its end: one of them)
            got = 0
            with open(d, errors='replace') as f:
                for line in f:
                    m = re.match(r'(?:summary|totals):\s+(\d+)', line)
                    if m:
                        got = int(m.group(1))
            counts.append(got)
            if self.keep:
                self.kept.append(d)
            else:
                os.unlink(d)
        return counts

    @staticmethod
    def _num(path):
        m = re.search(r'\.(\d+)$', path)
        return int(m.group(1)) if m else 0

    def _dumps(self):
        d = os.path.dirname(self.base)
        stem = os.path.basename(self.base)
        return [os.path.join(d, n) for n in os.listdir(d) if n.startswith(stem + '.')]


class Host:
    def __init__(self, exe, env, tag, cg=None, from_start=False, app=False):
        self.cg = cg
        self.app = app
        self.from_start = from_start
        self.sock = os.path.join(tempfile.gettempdir(), 'fxu-%d-%s.sock' % (os.getpid(), tag))
        try:
            os.unlink(self.sock)
        except OSError:
            pass
        self.err_path = os.path.join(tempfile.gettempdir(), 'fxu-%d-%s.err' % (os.getpid(), tag))
        self.err = open(self.err_path, 'w')
        # a host with a persisted-S0 cache (--s0-cache, #1805) saves S0 after
        # the DONE of a compile that took one: the next compile waits for it,
        # so that its count is its own
        self.s0_cache = bool(env.get('FLASHTEX_S0_CACHE'))
        self.p = subprocess.Popen((cg.argv() if cg else []) + [exe, '--socket', self.sock, '--once',
                                                               '--accept-timeout', '600'],
                                  stdout=subprocess.DEVNULL, stderr=self.err, env=env)
        if cg:
            cg.pid = self.p.pid
        while not os.path.exists(self.sock):
            if self.p.poll() is not None:
                sys.exit('%s: the host ended' % tag)
            time.sleep(0.005)
        # (the socket's file appears at bind, before the host listens: a
        # connect in between is refused, so it is tried again)
        t0 = time.monotonic()
        while True:
            self.s = socket.socket(socket.AF_UNIX)
            try:
                self.s.connect(self.sock)
                break
            except ConnectionRefusedError:
                self.s.close()
                if self.p.poll() is not None or time.monotonic() - t0 > 60:
                    raise
                time.sleep(0.01)
        self.f = self.s.makefile('rb')
        write_frame(self.s, 0x01, json.dumps({'protocol': 'display-list-v3', 'version': [3, 3],
                                              'client': 'incr-bench-unicode'}))
        read_frame(self.f)
        self.n = 0

    def compile(self, root, main, prev=None):
        """One compile: (frames, done, timings). With callgrind and `prev`
        (the last compile's page hashes by number), the count is also taken
        when the engine has written the first page that differs from it
        (`edited_ins`; callgrind's per-page dumps, `Callgrind`)."""
        self.n += 1
        req = {'id': self.n, 'root': os.path.join(root, 'src'), 'main': main, 'format': a.format,
               'shell_escape': 'default', 'output_dir': os.path.join(root, 'out')}
        if self.app:
            req['incremental'] = True
        i0 = instructions(self.p.pid)
        self.err.flush()
        err0 = os.path.getsize(self.err_path)
        if self.cg:
            if self.from_start and self.n == 1:
                self.cg.from_start()
            else:
                self.cg.begin()
        edited_idx = None
        n_page = 0
        t0 = time.time()
        write_frame(self.s, 0x02, json.dumps(req))
        frames = []
        first = None
        page_times = []
        while True:
            r = read_frame(self.f)
            if r is None:
                sys.exit('the host closed the connection')
            k, b = r
            if k == PAGE:
                page_times.append(time.time() - t0)
                if first is None:
                    first = page_times[-1]
                if prev is not None and edited_idx is None \
                        and prev.get(n_page) != hashlib.sha256(b).hexdigest():
                    edited_idx = n_page
                n_page += 1
            if k == DONE:
                d = json.loads(b)
                if d.get('id') == self.n:
                    break
            frames.append((k, b))
        done = time.time() - t0
        i1 = instructions(self.p.pid)
        ins = (i1 - i0) if i0 is not None and i1 is not None else None
        edited_ins = first_ins = None
        if self.cg:
            counts = self.cg.end()
            ins = sum(counts)
            # (the k-th page's dump is the k-th; the last page, when none
            # differs)
            k = edited_idx if edited_idx is not None else n_page - 1
            edited_ins = sum(counts[:k + 1]) if 0 <= k < len(counts) else ins
            first_ins = counts[0] if n_page and counts else ins
        if self.s0_cache and not a.no_s0_wait and (d.get('starts') or [None])[0] in ('fresh', 'format'):
            self.wait_s0_saved()
        return frames, d, dict(first=first, done=done, page_times=page_times, instructions=ins,
                               conv=conv_notes(self.err_path, err0),
                               edited_instructions=edited_ins, first_instructions=first_ins,
                               footprint=footprint(self.p.pid),
                               cg_dumps=list(self.cg.kept) if self.cg else [])

    def compile_cancelled(self, root, main, ms, between):
        """A compile cancelled `ms` milliseconds after it is sent, with
        `between()` run just before the cancel: its DONE."""
        self.n += 1
        req = {'id': self.n, 'root': os.path.join(root, 'src'), 'main': main, 'format': a.format,
               'shell_escape': 'default', 'output_dir': os.path.join(root, 'out')}
        write_frame(self.s, 0x02, json.dumps(req))
        time.sleep(ms / 1e3)
        between()
        write_frame(self.s, 0x03, json.dumps({'id': self.n}))
        while True:
            r = read_frame(self.f)
            if r is None:
                sys.exit('the host closed the connection')
            k, b = r
            if k == DONE:
                d = json.loads(b)
                if d.get('id') == self.n:
                    return d

    def saves(self):
        try:
            t = open(self.err_path, errors='replace').read()
        except OSError:
            return 0
        return t.count('"saved_s0"') + t.count('saving S0:')

    def wait_s0_saved(self, timeout=300):
        """The S0 save this compile started has ended (its writer says so
        on stderr); none is started for a compile whose S0 it already
        holds, which the timeout bounds."""
        self.err.flush()
        want = getattr(self, 'saves_seen', 0) + 1
        t = time.time()
        while time.time() - t < timeout and self.saves() < want:
            if self.p.poll() is not None:
                break
            time.sleep(0.05)
        self.saves_seen = self.saves()

    def close(self):
        try:
            write_frame(self.s, 0x04, '{}')
        except OSError:
            pass
        if self.s0_cache:
            # (a host waits for its S0 writer before it exits)
            try:
                self.p.wait(timeout=600)
            except subprocess.TimeoutExpired:
                pass
        self.p.kill()
        self.p.wait()
        try:
            os.unlink(self.sock)
        except OSError:
            pass


def conv_notes(path, at):
    """What the host's convergence notes (FLASHTEX_UNICODE_CONV_DEBUG=1,
    crates/flashtex-xetex/src/conv.rs) say of the compile whose standard
    error starts at byte `at`: the page its run restarted after, the page it
    jumped from (convergence) and the pages it typeset (from the restart to
    the jump, else to the end), or None without notes."""
    try:
        with open(path, 'rb') as f:
            f.seek(at)
            t = f.read().decode(errors='replace')
    except OSError:
        return None
    m = re.search(r'\[conv\] start (\w+): page (\d+)', t)
    if not m:
        return None
    j = re.search(r'\[conv\] jumped at page (\d+) to page (\d+)', t)
    tests = len(re.findall(r'^\[conv\] page \d+:', t, re.M))
    return dict(start=m.group(1), restart=int(m.group(2)), jumped=int(j.group(1)) if j else None, tests=tests)


class Snapshot(dict):
    """Every file under a directory, by relative path: its bytes, and in
    `times` its modification time in nanoseconds."""
    times = None


def snapshot(d):
    """Every file under d, by relative path (a Snapshot)."""
    out, times = {}, {}
    for dp, _, fs in os.walk(d):
        for n in fs:
            p = os.path.join(dp, n)
            rel = os.path.relpath(p, d)
            out[rel] = open(p, 'rb').read()
            times[rel] = os.stat(p).st_mtime_ns
    snap = Snapshot(sorted(out.items()))
    snap.times = times
    return snap


def restore(d, snap):
    """The files of `snap` in d, with the times they had: the reference
    compiles the measured directory's files as they were, and a host reads
    a file's modification time (an image's key is its path, size and time,
    crates/flashtex-xetex/src/out/images.rs, so a picture written anew
    would be another image in the display list)."""
    shutil.rmtree(d, ignore_errors=True)
    os.makedirs(d)
    for n, b in snap.items():
        p = os.path.join(d, n)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        open(p, 'wb').write(b)
        t = (getattr(snap, 'times', None) or {}).get(n)
        if t is not None:
            os.utime(p, ns=(t, t))


def as_work(b):
    """The reference's bytes with its root's path read as the measured one's."""
    return b.replace(REF_ROOT, WORK_ROOT)


# the length of each ITEMS opcode's operands (crates/display-list-v3's page.rs), where it is fixed
OPERANDS = {0x01: 14, 0x02: 17, 0x03: 4, 0x04: 4, 0x05: 8, 0x06: 8, 0x07: 0, 0x08: 0, 0x0B: 4, 0x0C: 4,
            0x0D: 1, 0x0E: 4, 0x11: 8, 0x12: 8, 0x15: 8}
SPAN = 0x0C
ITEMS, LINKS = 3, 4


def u32(b, at):
    return struct.unpack_from('<I', b, at)[0]


def span_places(b):
    """Where a PAGE or FORM frame's body holds a span number: its SPAN items' and its links'."""
    at = 124
    for _ in range(u32(b, 120)):
        kind, n = struct.unpack_from('<II', b, at)
        at += 8
        end = at + n
        if kind == ITEMS:
            p = at
            while p < end:
                op = b[p]
                p += 1
                if op == SPAN:
                    yield p
                if op in OPERANDS:
                    p += OPERANDS[op]
                elif op in (0x09, 0x0A):
                    p += 1 + 8 * b[p]
                elif op in (0x0F, 0x10):
                    p += 5 + 8 * b[p + 4]
                elif op in (0x13, 0x17):
                    p += 28 + 8 * struct.unpack_from('<H', b, p + 18)[0]
                elif op == 0x14:
                    p += 8 + u32(b, p + 4)
                elif op == 0x16:
                    n1 = u32(b, p)
                    n2 = u32(b, p + 4 + n1)
                    p += 9 + n1 + n2 + 8 * b[p + 8 + n1 + n2]
                else:
                    raise ValueError('item opcode 0x%02x' % op)
        elif kind == LINKS:
            p = at + 4
            for _ in range(u32(b, at)):
                yield p + 16
                p += 21
                p += 4 + u32(b, p)
                p += 4 + u32(b, p)
        at = end


def comparable(frames, fix=lambda b: b):
    """The frames a from-scratch compile must send alike: all but STARTED
    (pid, argv) and TOOL; DIAGNOSTIC without its id; a page's or form's
    spans as the files and lines they name (SOURCES), which a resident
    engine may number otherwise."""
    out = []
    files, spans = {}, {0: ('', 0)}
    for k, b in frames:
        if k in (STARTED, TOOL):
            continue
        b = fix(b)
        if k == SOURCES:
            j = json.loads(b)
            files.update(j.get('files', []))
            spans.update((s[0], (files[s[1]], s[2])) for s in j.get('spans', []))
            continue
        if k in (PAGE, FORM):
            b = bytearray(b)
            for at in span_places(b):
                name, line = spans[u32(b, at)]
                named = hashlib.sha256(('%s:%d' % (name, line)).encode()).digest()
                b[at:at + 4] = named[:4]
            b = bytes(b)
        if k == DIAG:
            j = json.loads(b)
            j.pop('id', None)
            b = json.dumps(j, sort_keys=True).encode()
        out.append((k, b))
    return out


ACCOUNTING_BLOCK = b"Here is how much of TeX's memory you used:"


def pt1(b):
    """A log with DESIGN.md §1.1's P-T1 normalisation (ruled 2026-09-29):
    the end-of-run memory block, `\\tracingstats` memory-usage lines and the
    output's byte count are accounting, compared apart (non-gating)."""
    out, skip = [], False
    for line in b.split(b'\n'):
        if line.startswith(ACCOUNTING_BLOCK):
            skip = True
            out.append(line)
            continue
        if skip:
            if line.startswith(b' '):
                continue
            skip = False
        if line.startswith(b'Memory usage before') or b'still untouched' in line:
            continue
        line = re.sub(rb'(Output written on .* \(\d+ pages?), \d+ bytes\)', rb'\1)', line)
        out.append(line)
    return b'\n'.join(out)


def done_fields(d):
    return {k: d.get(k) for k in ('status', 'exit_code', 'pages', 'passes')}


def letter_at(src, p):
    """The non-ASCII letter whose UTF-8 bytes start at p, or None."""
    if src[p] < 0x80:
        return None
    for n in (2, 3, 4):
        try:
            c = src[p:p + n].decode()
        except UnicodeDecodeError:
            continue
        return c if c.isalpha() else None
    return None


# letters of the same script, for edits of a non-ASCII letter
SCRIPTS = [
    ('\u4e00', '\u9fff', '\u6587\u5b57\u6392\u7248\u7cfb\u7edf\u8bbe\u8ba1'),  # CJK ideographs
    ('\u0600', '\u06ff', '\u0628\u062a\u062b\u062c\u062d\u062f\u0631\u0633'),  # Arabic
    ('\u0590', '\u05ff', '\u05d0\u05d1\u05d2\u05d3\u05d4\u05d5\u05d6\u05d7'),  # Hebrew
    ('\u0370', '\u03ff', '\u03b1\u03b2\u03b3\u03b4\u03b5\u03b6\u03b7\u03b8'),  # Greek
    ('\u0400', '\u04ff', '\u0430\u0431\u0432\u0433\u0434\u0435\u0436\u0437'),  # Cyrillic
]


def same_script(c, rng):
    for lo, hi, pool in SCRIPTS:
        if lo <= c <= hi:
            return rng.choice([x for x in pool if x != c])
    return rng.choice('abcdefghijklmnopqrstuvwxyz')


def prose_positions(src):
    """Letters inside prose words (not commands, not math) of the body
    (incr_bench.py's rule), and the first byte of each non-ASCII letter of a
    body line that starts with one (CJK, Arabic, ... prose)."""
    cands = []
    body_start = src.find(b'\\begin{document}')
    for m in re.finditer(rb'[^\n]*\n', src):
        ls = m.start()
        if ls < body_start or letter_at(src, ls) is None:
            continue
        line = m.group(0)
        k = 0
        while k < len(line):
            c = letter_at(line, k)
            if c is not None:
                cands.append(ls + k)
                k += len(c.encode())
            else:
                k += 1
    cands += ascii_prose_positions(src)
    return sorted(cands)


def ascii_prose_positions(src):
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
            if in_cmd or dollars % 2 == 1 or ch in '{}':
                continue
            if ch.isalpha() and ch.islower() and k > 0 and (chr(line[k - 1]).isalpha() or line[k - 1] == 32):
                cands.append(ls + k)
    return cands


def paragraph_starts(src):
    body = src.find(b'\\begin{document}')
    end = src.rfind(b'\\end{document}')
    return [m.start() + 1 for m in re.finditer(rb'\n\n(?=[A-Z])', src) if body < m.start() < end]


def word_end(src, p):
    while p < len(src) and chr(src[p]).isalpha():
        p += 1
    return p


def structural(kind, src, p, i, rng):
    """incr_bench.py's structural edits near p (None where none applies)."""
    if kind == 'section':
        starts = paragraph_starts(src)
        if not starts:
            return None
        q = min(starts, key=lambda s: abs(s - p))
        return src[:q] + ('\\section{Inserted %d}\\label{sec:ins%d}\n\n' % (i, i)).encode() + src[q:]
    if kind == 'label':
        q = word_end(src, p)
        return src[:q] + ('\\label{lab:new%d}' % i).encode() + src[q:]
    if kind == 'footnote':
        q = word_end(src, p)
        return src[:q] + ('\\footnote{An inserted note %d.}' % i).encode() + src[q:]
    if kind == 'ref':
        labs = re.findall(rb'\\label\{([^}]*)\}', src)
        if not labs:
            return None
        q = word_end(src, p)
        how = rng.choice(['ref', 'pageref'])
        return src[:q] + (' (see \\%s{%s})' % (how, rng.choice(labs).decode())).encode() + src[q:]
    if kind in ('unlabel', 'unsection'):
        pat = rb'\\label\{[^}]*\}' if kind == 'unlabel' else rb'\\section\{[^}\n]*\}'
        ms = list(re.finditer(pat, src))
        if not ms:
            return None
        m = min(ms, key=lambda m: abs(m.start() - p))
        return src[:m.start()] + src[m.end():]
    return None


def make_edit(kind, src, p, rng, i=0):
    c = letter_at(src, p)
    if c is not None and kind in ('replace', 'insert', 'delete'):
        # a non-ASCII letter: edited as a whole character
        n = len(c.encode())
        if kind == 'replace':
            return src[:p] + same_script(c, rng).encode() + src[p + n:]
        if kind == 'insert':
            return src[:p] + same_script(c, rng).encode() + src[p:]
        return src[:p] + src[p + n:]
    if kind == 'replace':
        c = src[p]
        return src[:p] + bytes([rng.choice([x for x in b'abcdefghijklmnopqrstuvwxyz' if x != c])]) + src[p + 1:]
    if kind == 'insert':
        return src[:p] + bytes([rng.choice(b'abcdefghijklmnopqrstuvwxyz')]) + src[p:]
    if kind == 'delete':
        return src[:p] + src[p + 1:]
    if kind == 'sentence':
        return src[:p] + b' lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor' + src[p:]
    if kind in edits.STRUCTURAL_KINDS:
        return structural(kind, src, p, i, rng)
    if kind in edits.ALL_KINDS and hasattr(edits, kind):
        return edits.apply(kind, src, p)
    return None


def main():
    # (short paths: the log wraps lines at 79 columns, and the reference's
    # path is replaced by the measured one's in what it wrote)
    base = tempfile.mkdtemp(prefix='fxu-', dir='/tmp')
    work = os.path.join(base, 'fxuwrk')
    ref = os.path.join(base, 'fxuref')  # as long as the other
    if os.path.isdir(a.srcdir):
        shutil.copytree(a.srcdir, os.path.join(work, 'src'))
    else:
        os.makedirs(os.path.join(work, 'src'))
        shutil.copy(a.srcdir, os.path.join(work, 'src', a.doc + '.tex'))
    global WORK_ROOT, REF_ROOT
    WORK_ROOT, REF_ROOT = work.encode(), ref.encode()
    env = dict(os.environ, FLASHTEX_PIN_CLOCK=a.clock)
    env.pop('SOURCE_DATE_EPOCH', None)
    henv = dict(env)
    for kv in a.host_env:
        k, v = kv.split('=', 1)
        henv[k] = v
    cg = (lambda tag: Callgrind(a.callgrind, tag)) if a.callgrind else (lambda tag: None)
    if a.app and a.verify:
        sys.exit('--app sends only the pages that changed: not with --verify')
    app = a.app
    host = Host(a.host, henv, 'm', cg('m'), app=app)
    refhost = None
    if a.verify:
        renv = dict(env, FLASHTEX_UNICODE_INPROCESS='0', FLASHTEX_UNICODE_SPARES='0')
        refhost = Host(a.host, renv, 'r')
    out = open(a.out, 'a') if a.out else None
    main_tex = a.doc + '.tex'
    results = []
    prev_pages = {}

    def one(content, tag):
        nonlocal prev_pages
        open(os.path.join(work, 'src', main_tex), 'wb').write(content)
        pre = snapshot(work)
        frames, d, t = host.compile(work, main_tex, prev_pages)
        pages = [b for k, b in frames if k == PAGE]
        n = d.get('pages') or 0
        last = pages[-n:] if n else []
        # the edited page: the first page received whose frame differs from
        # the previous compile's page of the same number (a pass sends its
        # pages from the first, so page `idx` of the stream is page
        # `idx mod n` of its pass)
        edited = None
        if app and pages and tag != 'cold':
            edited = t['page_times'][0]
        for idx, b in enumerate(pages if edited is None else []):
            if prev_pages.get(idx % max(n, 1)) != hashlib.sha256(b).hexdigest():
                edited = t['page_times'][idx]
                break
        if edited is None:
            edited = t['page_times'][-1] if t['page_times'] else t['done']
        prev_pages = {i: hashlib.sha256(b).hexdigest() for i, b in enumerate(last)}
        r = dict(tag=tag, status=d.get('status'), passes=d.get('passes'), pages=n,
                 first_ms=round(1e3 * (t['first'] or 0), 1), edited_ms=round(1e3 * edited, 1),
                 done_ms=round(1e3 * t['done'], 1),
                 instructions_m=round(t['instructions'] / 1e6, 1) if t['instructions'] is not None else None,
                 edited_instructions_m=(round(t['edited_instructions'] / 1e6, 1)
                                        if t.get('edited_instructions') is not None else None),
                 first_instructions_m=(round(t['first_instructions'] / 1e6, 1)
                                       if t.get('first_instructions') is not None else None),
                 cg_dumps=t.get('cg_dumps') or None,
                 mode=d.get('mode'), starts=d.get('starts'),
                 footprint_mb=(t['footprint'] or (None, None))[0], peak_mb=(t['footprint'] or (None, None))[1],
                 sources=sum(1 for k, _ in frames if k == SOURCES), sent=len(pages))
        c = t.get('conv')
        if c is not None:
            # the pages this compile typeset: from its restart to where it
            # converged, else to the end (all of them, for a run from S0
            # or the start)
            r['restart'] = c['restart']
            r['jumped'] = c['jumped']
            r['typeset'] = (c['jumped'] if c['jumped'] is not None else n) - c['restart']
        if refhost is not None:
            got = snapshot(work)
            restore(ref, pre)
            rframes, rd, _ = refhost.compile(ref, main_tex)
            want = {n: as_work(b) for n, b in snapshot(ref).items()}
            bad = []
            accounting = []
            for name in sorted(set(got) | set(want)):
                a, b = got.get(name), want.get(name)
                if a != b and name.endswith('.log') and a is not None and b is not None \
                        and pt1(a) == pt1(b):
                    accounting.append(name)
                    continue
                if a != b:
                    bad.append(name)
                    os.makedirs(os.path.join(base, 'mm'), exist_ok=True)
                    safe = re.sub(r'[^A-Za-z0-9_.-]', '_', tag)
                    for side, snap in (('got', got), ('ref', want)):
                        if name in snap:
                            open(os.path.join(base, 'mm', '%s.%s.%s' % (safe, side, name.replace('/', '_'))), 'wb').write(snap[name])
            if comparable(frames) != comparable(rframes, as_work):
                bad.append('display-list')
            if done_fields(d) != done_fields(rd):
                bad.append('done %s vs %s' % (done_fields(d), done_fields(rd)))
            r['mismatch'] = bad
            if accounting:
                r['accounting'] = accounting
        results.append(r)
        line = json.dumps(r)
        print(line, flush=True)
        if out:
            out.write(line + '\n')
            out.flush()
        return r

    src = open(os.path.join(work, 'src', main_tex), 'rb').read()
    one(src, 'cold')
    # (a main file whose body is in other files gets no keystrokes)
    if a.keys and b'\\begin{document}' in src and b'\\end{document}' in src:
        end = src.index(b'\\end{document}')
        if a.at == 'end':
            anchor = end
        elif re.fullmatch(r'[A-Za-z]+', a.at) and a.at != 'mid':
            # a marker in the text (the M3 bench's `EDITPOINT`): typed
            # right after it, as tools/unicode-m3/latency.py edits
            anchor = src.index(a.at.encode()) + len(a.at)
        else:
            frac = 0.5 if a.at == 'mid' else float(a.at)
            begin = src.index(b'\\begin{document}') + len(b'\\begin{document}')
            anchor = src.index(b'\n', begin + int((end - begin) * frac)) + 1
        cur = src
        at = anchor
        for i in range(a.keys):
            ch = a.key_text[i % len(a.key_text)].encode()
            cur = cur[:at] + ch + cur[at:]
            at += len(ch)
            one(cur, 'key%d' % (i + 1))
        src = cur
    if a.trials:
        rng = random.Random(a.seed)
        kinds = edits.parse_kinds(a.kinds)
        cands = prose_positions(src)
        for i in range(a.trials):
            if not cands:
                break
            p = rng.choice(cands)
            kind = rng.choice(kinds)
            new = make_edit(kind, src, p, rng, i)
            if new is None:
                continue
            if a.interleave:
                # the second edit: another kind, anywhere (before the first
                # one about half the time), saved while the first compiles
                q = rng.choice(cands)
                second = make_edit(rng.choice(kinds), new, min(q, len(new) - 1), rng, i + 1000)
                if second is None:
                    second = new
                ms = rng.uniform(0, 15)
                path = os.path.join(work, 'src', main_tex)
                open(path, 'wb').write(new)
                d = host.compile_cancelled(work, main_tex, ms,
                                           lambda: open(path, 'wb').write(second))
                print(json.dumps(dict(tag='%d:%s@%d interrupted after %.1f ms' % (i, kind, p, ms),
                                      status=d.get('status'), starts=d.get('starts'))), flush=True)
                one(second, '%d:second-after-interrupt' % i)
            else:
                one(new, '%d:%s@%d' % (i, kind, p))
            one(src, '%d:revert' % i)
    if a.reopen:
        host.close()
        host = Host(a.host, henv, 'm2', cg('m2'), from_start=True, app=a.app)
        one(src, 'reopen')
    host.close()
    if refhost is not None:
        refhost.close()
    summary = dict(doc=a.srcdir, compiles=len(results),
                   verified=sum(1 for r in results if r.get('mismatch') == []),
                   mismatches=sum(1 for r in results if r.get('mismatch')),
                   accounting=sum(1 for r in results if r.get('accounting')))
    print(json.dumps(summary), flush=True)
    if not a.keep and summary['mismatches'] == 0:
        shutil.rmtree(base)
    else:
        print('work directory: %s' % base, file=sys.stderr)
    sys.exit(1 if summary['mismatches'] else 0)


main()
