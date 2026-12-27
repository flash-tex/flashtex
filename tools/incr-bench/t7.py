#!/usr/bin/env python3
"""t7.py: the T7 latency gate (DESIGN.md §8 T7, §1.2's targets, §12's P4 exit gate).

usage: t7.py [--build] [--engine NAME] [--docs plain-10,full-1000,...] [--phases P,...]
             [--keys N] [--preamble N] [--reopen N] [--gap-ms MS] [--order fixed|rotate|shuffle]
             [--out DIR] [--baseline FILE] [--write-baseline FILE] [--max-load L]
             [--require-reference] [--wait-load L] [--wait-max S] [--host-args ARGS] [--quick]
       t7.py --check OUT/summary.json [--baseline FILE] [--max-load L] [--require-reference]

Everything goes through the engine host's Unix socket with the display-list-v3 protocol
(docs/protocol/display-list-v3.md), as the app talks to it: `flashtex-host --socket` is started
here as a separate process, and the keystrokes are typed by `dl3-keys` (the harness's socket
client, crates/display-list-v3/src/bin/dl3-keys.rs). One host session per document, as the app
runs one host per open document. The documents: gen.py's plain-N and full-N (mkdocs.py), and, when
named in --docs, the books infdesc and infdesc-x2 (mkbook.py: Infinite Descent fetched at a pinned
commit, and the book twice, the owner's 1,142-page heavy benchmark), whose in-body keystrokes go
into a chapter (docspec.py) and whose preamble edits into the main file. The phases:

  letter@start, letter@middle, letter@end   a letter inserted into a word and deleted again, in a
                                            prose line on a page 2 %, 50 % and 98 % into the document
  sentence@middle                           twelve words inserted and deleted (the paragraph reflows)
  newline@middle                            the space after a word becomes a line break and back
                                            (edits.py's `newline`: only later input lines move)
  split@middle                              that space becomes a blank line (edits.py's `split`), and
                                            the blank line a space again (edits.py's `join` of it)
  typing@50ms … typing@150ms               letter@middle's place typed on a clock (dl3-keys --interval-ms:
                                            two letters typed and deleted in turn, "x", "xy", "y", none, so
                                            that no keystroke's text is that of the three before it;
                                            keystroke k sent at k x 50, 60, 80, 100 or 150 ms, whatever the
                                            host is doing; 50 ms is about 240 words per minute, 60 ms 200:
                                            the owner's 2026-10-06 requirement that typing below 240 wpm
                                            meets the target), so most keystrokes arrive while the previous
                                            compile's background work runs: the case a user typing
                                            meets and the phases above, which wait for DONE, never do.
                                            A keystroke's time runs to the watched page from its own
                                            compile or a later one; one not painted by its own compile
                                            is a miss (every keystroke gets its own page)
  preamble                                  a \\newcommand line after the \\documentclass line, added
                                            and removed: S0 changes, a full run from the format
  open                                      first, before the others, on a host of its own: the
                                            document's first open as the app opens it (dl3-coldopen:
                                            no output files, a fresh S0 cache, the external tools on)
                                            to page 1, to every page seen and to DONE once the tools
                                            settle. The books only, unless `open` is named in --phases

Real documents (realdocs.json, mkreal.py; lane REAL-DOC-GATE, 2026-10-24): documents people wrote,
named in --docs: infdesc-x2 (the owner's 1,142 pages), a long arXiv paper, a real beamer deck and a
book-class thesis. The owner found typing on page 883 of infdesc-x2 taking 32 s and freezing the
editor, which no generated document showed. A real document has SITES, places in it to type
(realdocs.json: a file, and the page or the line there, from the oracle's pdflatex run), and
runs two phases at each site and nothing else:

  letter@SITE                               letter@middle's edit at the site, each key after DONE
  typing@50ms@SITE                          typing@50ms's at the site: keys 50 ms apart, on a clock

or, at a site that names its rows (realdocs.json `kinds`):

  stop@SITE                                 words typed at a place nothing was typed near before: the
                                            first four keys each as soon as the one before brought a
                                            page, each later one when the compile before has just
                                            rejoined the old run (dl3-keys --stop-rejoined). The app
                                            stuck there (lane inf-speed, 2026-12-26: the owner's keys
                                            at Infinite Descent's discrete-random-variables, line 537):
                                            the run so stopped was kept without a restart point near
                                            the place, and every later key began at the chapter's
                                            start, about 30 pages and 1.3 s each. No compile after the
                                            first may re-typeset more than STRAY_PAGES pages; up to the
                                            site's `known_strays` that do are a known miss. No clock is
                                            gated
  words@burst@SITE                          words typed, every key as soon as the one before brought a
                                            page: a key always waits. Judged as stop@, and no compile
                                            after the first may typeset more than PAST_EDIT pages past
                                            the edited one (lane inf-speed, 2026-12-26: a host that went
                                            on for four gave 7 of 24 keys 50 ms apart a page of their
                                            own at functions, line 317)
  words@burst-1@SITE, words@burst+3@SITE    the same with another page visible than the edited one: the
                                            one before (what the app sends when it shows above a line
                                            near a page's top) and three on (the preview scrolled)

Their target is DESIGN.md §1.2's for the slowest supported Mac (owner, 2026-10-06): key -> preview
commit <= 20 ms p95 for keys 50 ms apart on 1,000-page documents and on Infinite Descent x2
(realdocs.json `target_ms`), here to the edited page's PAGE frame. A row passes only when the
edited page arrives within it for every key and, typing@, every key is painted by its own compile.
A host page count other than the oracle's (realdocs.json `pages`) is a warning: T4's question. `--sites A,B` keeps those
sites only (the PR CI's quick row: --docs infdesc-x2 --sites x2-late --phases typing@50ms@site).
`--phases` names a real document's phases by kind: letter@site, typing@50ms@site.

Documents: plain-N and full-N (gen.py) and two beamer decks (genbeamer.py, lane BEAMER-LATENCY):
beamer-5, the owner's five-frame deck, and beamer-30, thirty frames with a theme, sections and
overlays. A beamer frame's body is typeset at `\\end{frame}`, so dl3-keys cannot place a frame's
prose line on a page; a deck gives its edit lines in `docs/DOC/t7.json`, and `--at F` becomes
`--line N --page P` there (`located`).

The six in-body phases run in `--order` (default `rotate`: document i starts at phase i mod 6, so
no phase always follows the same one: each phase carries the host's state, its checkpoint history
and its RSS, over to the next); the typing phases follow them, the preamble always runs last (its
full runs replace the history), then `reopen`: the host is stopped, the document is edited on disk, and a new host
process with the same S0 cache opens it (DESIGN.md §5.1).

Measured per keystroke, client side of the socket: COMPILE written to the watched (edited)
page's PAGE frame read (`edited_page_ms`): **the host's share of the gated edit quantity**
(DESIGN.md §1.2, owner decision 1: key event -> preview commit <= 16 ms p95, split host <= 11 ms
and app <= 4 ms); to the first PAGE frame (`first_page_ms`: the first changed page) and to DONE
(`done_ms`: the background re-typesetting); from the host's DONE whether the run converged
(`converged_at`) and how many pages it re-typeset (`typeset_pages`); and whether the client's
pages were kept current: later pages marked stale before they were refreshed, all current at DONE
(dl3-keys' `stale_marked`, `complete`; a missing `complete` counts as not current). Host RSS: the
peak (`wait4` ru_maxrss) of each host.

Samples: the first keystroke of every phase (and the first reopen) is a warm-up and is dropped
from the statistics (kept in raw). `--keys`, `--typing-keys` and `--preamble` are the keystrokes
sent, forced even (every edit is undone, so the next phase sees the document unchanged; typing keys
to a multiple of 4, the typist's cycle): 20 keys give 19 samples, 40 typing keys 39, 14 preamble edits 13. `--reopen 13` gives 12. A row with fewer than 12 samples is gated on its
maximum, not its p95.

Gate (§1.2):
  in-body edits   host share <= 11 ms p95 (every kind, any size; decision 1), typing@ included,
                  where also every keystroke must be painted by its own compile
  preamble        <= 400 ms to the first visible page (page 1, the viewport): host side; §1.2 gives
                  no host/app split for it
  open            report-only (one sample each): page 1 against §1.2's "visible page <= 1 s after open",
                  every page seen and DONE without a target. Gating real documents is lane REAL-DOC-GATE's.
  reopen          report-only. Decision 8: a pre-warmed host does not count, and reopen is met by
                  the app's stored pages, which a host-socket harness cannot see. Reported: the
                  host's share of a cold reopen (spawn -> listening -> page 1 from the persisted
                  S0) and, for comparison only, page 1 from a host already listening.
A row passes only when it meets its target: there is no noise margin.
Convergence and background pages are "measured and held" (§5.3, §12): with `--baseline`
(default tools/incr-bench/t7-baseline.json) a row fails when its convergence rate falls more than
0.15 below the baseline's or its median re-typeset pages exceed the baseline's by more than
25 % + 2; a row the baseline lacks is reported as a warning.

Reference conditions: a run is NON-REFERENCE (said in the table and the verdict, and in `--check`)
when it was on battery, in macOS Low Power Mode, under a thermal or CPU speed limit, with a load1
above `--max-load` (default half the cores) before, during or after, when a Linux cgroup CPU quota
over it throttled during the run (a shared slice's quota stops every thread in it until the next
period, up to 100 ms, so the wall times measure the quota), or when its power state was not
recorded. The `off-CPU` column says how much of each row's time to its page the engine thread spent
descheduled. Its misses still count; `--require-reference` makes a non-reference run that
otherwise passes exit 3.

Exit: 0 all gated targets met; 1 a target missed (or a page never arrived, or pages were not kept
current, or a held rate fell); 2 the harness failed (an unknown --docs or --phases value, a host
or dl3-keys failure, which ends that document only: its phases that ran are summarised and the
other documents still run); 3 see --require-reference.
Output: OUT/raw/*.jsonl (dl3-keys' lines), OUT/summary.json, OUT/table.md, OUT/environment.txt.
"""
import argparse
import json
import os
import queue
import random
import shutil
import subprocess
import sys
import threading
import time

S = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, S)
import docspec  # noqa: E402
W = os.path.dirname(os.path.dirname(S))
IB = os.environ.get('INCR_BENCH_DIR', '/tmp/incr-bench')
DOCS = ['plain-10', 'full-10', 'plain-100', 'full-100', 'plain-300', 'full-300', 'plain-1000', 'full-1000',
        'beamer-5', 'beamer-30']
# books (mkbook.py, fetched at a pinned commit when named in --docs; not in the default list):
# Infinite Descent, and the owner's heavy benchmark of 2026-10-06, the book twice (1,142 pages)
BOOKS = ['infdesc', 'infdesc-x2']
# (phase, dl3-keys arguments); the in-body ones are ordered by --order, the preamble runs last
BODY_PHASES = [
    ('letter@start', ['--kind', 'letter', '--at', '0.02']),
    ('letter@middle', ['--kind', 'letter', '--at', '0.5']),
    ('letter@end', ['--kind', 'letter', '--at', '0.98']),
    ('sentence@middle', ['--kind', 'sentence', '--at', '0.5']),
    ('newline@middle', ['--kind', 'newline', '--at', '0.5']),
    ('split@middle', ['--kind', 'split', '--at', '0.5']),
]
# continuous typing: a letter typed and deleted on a clock (dl3-keys --interval-ms), whatever the host
# is doing, so most keystrokes arrive while the previous compile's background work (re-typesetting to
# convergence, tests, the jump, the next restore prepared) still runs: the user's case, which the
# in-body phases above never meet, since each of their keystrokes waits for DONE and --gap-ms more
TYPING_PHASES = [
    ('typing@50ms', ['--kind', 'letter', '--at', '0.5', '--interval-ms', '50']),
    ('typing@60ms', ['--kind', 'letter', '--at', '0.5', '--interval-ms', '60']),
    ('typing@80ms', ['--kind', 'letter', '--at', '0.5', '--interval-ms', '80']),
    ('typing@100ms', ['--kind', 'letter', '--at', '0.5', '--interval-ms', '100']),
    ('typing@150ms', ['--kind', 'letter', '--at', '0.5', '--interval-ms', '150']),
]
TYPING_NAMES = {p for p, _ in TYPING_PHASES}
PREAMBLE = ('preamble', ['--kind', 'preamble', '--at', '0.5'])
# a real document's phases, by kind (realdocs.json; `--phases` names these): at each of its sites
REAL_KINDS = [('letter@site', ['--kind', 'letter']), ('typing@50ms@site', ['--kind', 'letter', '--interval-ms', '50']),
              ('typing@150ms@site', ['--kind', 'letter', '--interval-ms', '150'])]
HOST_STDERR = '{host stderr}'  # dl3-keys --stop-rejoined's LOG, known when the host runs
# at a site that names them (`kinds`), in place of REAL_KINDS
TYPED_KINDS = [('stop@site', ['--kind', 'words', '--burst', '--stop-rejoined', HOST_STDERR]),
               ('words@burst@site', ['--kind', 'words', '--burst'])]
TYPED_KINDS += [(f'words@burst{n:+d}@site', TYPED_KINDS[1][1] + ['--visible', str(n)]) for n in (-1, 3)]
STOP_KEYS, STRAY_PAGES = 8, 10
WORDS_KEYS, PAST_EDIT = 12, 1
PHASE_NAMES = (['open'] + [p for p, _ in BODY_PHASES] + [p for p, _ in TYPING_PHASES] + [PREAMBLE[0], 'reopen']
               + [k for k, _ in REAL_KINDS + TYPED_KINDS])
REAL_SPEC = os.path.join(S, 'realdocs.json')
REAL = json.load(open(REAL_SPEC)) if os.path.exists(REAL_SPEC) else dict(target_ms=20.0, docs={})
# §1.2: the host's share of the edit gate (decision 1), the preamble row
TARGET = {'edit': 11.0, 'preamble': 400.0}
REOPEN_APP_TARGET = 100.0  # the app's row (stored pages), for reference only
SMALL_N = 12
CONV_TOL, BG_TOL = 0.15, (1.25, 2)
REOPEN_COLD = "reopen: host's share, cold (spawn -> page 1)"
REOPEN_WARM = 'reopen: host already listening (not counted, decision 8)'
# The first open (lane COLD-OPEN; DESIGN.md §1.2 "Opening": the visible page <= 1 s after open, the
# rest streaming in): report-only rows from one cold open of each book (of every document when
# `open` is named in --phases)
OPEN_TARGET = 1000.0
OPEN_ROWS = (('open: first visible page', 'first_page_ms', OPEN_TARGET),
             ('open: all pages seen', 'all_seen_ms', None),
             ('open: DONE, all pages final', 'done_ms', None))


def pct(v, p):
    v = sorted(v)
    return v[round((len(v) - 1) * p)] if v else None


def stats(v):
    return dict(n=len(v), p50=pct(v, .5), p95=pct(v, .95), max=pct(v, 1.0))


def uptime():
    return subprocess.run(['uptime'], capture_output=True, text=True).stdout.strip()


def load1():
    return round(os.getloadavg()[0], 2)


def run(cmd):
    try:
        return subprocess.run(cmd, capture_output=True, text=True).stdout
    except OSError:
        return ''


def power_state():
    """The conditions that make a latency run a reference run or not: power source, battery,
    Low Power Mode, thermal/CPU speed limits (macOS `pmset`; Linux: the mains supply only), load."""
    p = dict(source=None, battery_pct=None, low_power_mode=None, thermal=None, thermal_limited=None,
             load=[round(x, 2) for x in os.getloadavg()], ncpu=os.cpu_count())
    if sys.platform == 'darwin':
        batt = run(['pmset', '-g', 'batt'])
        p['source'] = 'AC' if "'AC Power'" in batt else 'battery' if "'Battery Power'" in batt else None
        for tok in batt.split():
            if tok.endswith('%;') and tok[:-2].isdigit():
                p['battery_pct'] = int(tok[:-2])
        for l in run(['pmset', '-g']).split('\n'):
            if 'lowpowermode' in l:
                p['low_power_mode'] = l.split()[-1] == '1'
        therm = [l.strip() for l in run(['pmset', '-g', 'therm']).split('\n') if l.strip()]
        p['thermal'] = '; '.join(therm)
        limited = False
        for l in therm:
            if '=' in l:
                k, v = [x.strip() for x in l.split('=', 1)]
                if k.endswith('Speed_Limit') and v.isdigit() and int(v) < 100:
                    limited = True
            elif 'level' in l.lower() and not l.startswith('Note: No'):
                limited = True
        p['thermal_limited'] = limited
    elif sys.platform.startswith('linux'):
        p['cpu_throttle'] = cgroup_throttle()
        base = '/sys/class/power_supply'
        try:
            for d in os.listdir(base):
                if open(f'{base}/{d}/type').read().strip() == 'Mains':
                    p['source'] = 'AC' if open(f'{base}/{d}/online').read().strip() == '1' else 'battery'
        except OSError:
            pass
        if p['source'] is None and os.path.isdir(base) and not os.listdir(base):
            p['source'] = 'AC'  # no supply at all: a desktop or server
    return p


def cgroup_throttle():
    """Linux cgroup v2: {cgroup: [periods, throttled periods, throttled us]} for this process's cgroup
    and every ancestor with a CPU limit (`cpu.max` not `max`). The hosts are this process's children, in
    its cgroup: when a CPU quota there or above it runs out, every thread under it stops until the next
    period (100 ms by default) whatever the engine is doing, and the wall times measure the quota."""
    out = {}
    try:
        rel = [l.split('::', 1)[1].strip() for l in open('/proc/self/cgroup') if l.startswith('0::')][0]
    except (OSError, IndexError):
        return out
    parts = [x for x in rel.split('/') if x]
    for i in range(len(parts), 0, -1):
        d = '/sys/fs/cgroup/' + '/'.join(parts[:i])
        try:
            if open(f'{d}/cpu.max').read().split()[0] == 'max':
                continue
            st = dict(l.split() for l in open(f'{d}/cpu.stat') if l.strip())
        except (OSError, ValueError, IndexError):
            continue
        out['/'.join(parts[:i])] = [int(st.get(k, 0)) for k in ('nr_periods', 'nr_throttled', 'throttled_usec')]
    return out


def throttle_issues(before, after):
    """The cgroups whose CPU quota throttled during the run (between two `cgroup_throttle`s)."""
    out = []
    for cg, b in (before or {}).items():
        a = (after or {}).get(cg)
        if not a:
            continue
        periods, thr, us = (a[i] - b[i] for i in range(3))
        if thr > 0:
            out.append(f'CPU quota of {cg.rsplit("/", 1)[-1]} throttled {thr} of {periods} periods '
                       f'({us / 1e6:.1f} s stopped)')
    return out


def reference_issues(summ, rows, max_load=None):
    """Why a run is not a reference run ([] when it is)."""
    pw = summ.get('power') or {}
    before, after = pw.get('before'), pw.get('after')
    out = [] if before else ['power state not recorded']
    for when, s in (('start', before or {}), ('end', after or {})):
        if s.get('source') == 'battery':
            out.append(f'on battery at {when} ({s.get("battery_pct")} %)')
        elif s.get('source') is None and s:
            out.append(f'power source unknown at {when}')
        if s.get('low_power_mode'):
            out.append(f'Low Power Mode on at {when}')
        if s.get('thermal_limited'):
            out.append(f'thermal limit at {when}: {s.get("thermal")}')
    out += throttle_issues((before or {}).get('cpu_throttle'), (after or {}).get('cpu_throttle'))
    limit = max_load if max_load is not None else ((before or {}).get('ncpu') or os.cpu_count() or 2) / 2
    loads = [x['load'][0] for x in (before, after) if x] + [x for r in rows for x in r.get('load', [])]
    if loads and max(loads) > limit:
        out.append(f'load1 up to {max(loads):.1f} (> {limit:.1f})')
    return list(dict.fromkeys(out))


LIMIT_GB = 0.0  # --limit-gb


def rss_of(pid):
    """Resident bytes of `pid` now (Linux /proc; elsewhere ps, coarser); 0 if it is gone."""
    try:
        with open(f'/proc/{pid}/status') as f:
            for line in f:
                if line.startswith('VmRSS:'):
                    return int(line.split()[1]) * 1024
        return 0
    except FileNotFoundError:
        pass
    except OSError:
        return 0
    try:
        r = subprocess.run(['ps', '-o', 'rss=', '-p', str(pid)], capture_output=True, text=True)
        return int(r.stdout.strip() or 0) * 1024
    except (OSError, ValueError):
        return 0


class Host:
    """flashtex-host --socket, our own child; stopped by its handle (never by name)."""

    def __init__(self, eng, sock, s0, log, extra, more_env={}):
        if os.path.exists(sock):
            os.unlink(sock)
        env = dict(os.environ, FLASHTEX_POOL=f'{eng}/pdftex.pool',
                   FLASHTEX_FORMATS=os.path.join(os.path.dirname(eng), 'fmt-' + os.path.basename(eng)),
                   SOURCE_DATE_EPOCH='0', FORCE_SOURCE_DATE='1', **more_env)
        self.sock = sock
        self.lines = queue.Queue()
        self.saved = 0
        self.s1 = []
        self.startup = None
        t0 = time.perf_counter()
        self.p = subprocess.Popen([f'{eng}/flashtex-host', '--socket', sock, '--s0-cache', s0] + extra,
                                  stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=open(log, 'a'), text=True, env=env)
        threading.Thread(target=self._read, daemon=True).start()
        self.killed_at_limit = False
        if LIMIT_GB:
            threading.Thread(target=self._watch, daemon=True).start()
        deadline = time.time() + 600
        while True:
            try:
                l = self.lines.get(timeout=max(0.01, deadline - time.time()))
            except queue.Empty:
                self.stop()
                raise RuntimeError(f'flashtex-host did not listen (see {log})')
            if l is None:
                raise RuntimeError(f'flashtex-host exited before listening (see {log})')
            if l.startswith('flashtex-host: listening'):
                break
            if l.startswith('flashtex-host: {') and self.startup is None:
                self.startup = l[len('flashtex-host: '):]
        self.ready_ms = (time.perf_counter() - t0) * 1e3

    def _watch(self):
        """Kill the host (by its PID) once its resident memory passes --limit-gb, so that a
        regression cannot take the machine down (mem_gate.sh)."""
        while self.p.poll() is None:
            if rss_of(self.p.pid) > LIMIT_GB * 2**30:
                self.killed_at_limit = True
                print(f'  host RSS above the {LIMIT_GB} GB limit: killed', flush=True)
                self.p.kill()
                return
            time.sleep(0.05 if os.path.exists('/proc') else 0.25)

    def _read(self):
        for l in self.p.stdout:
            l = l.rstrip('\n')
            if '"saved_s0"' in l:
                self.saved += 1
            # (S1, lane COLD-OPEN: saved, or why not)
            if '"saved_s1"' in l or '"no_s1"' in l:
                self.s1.append(l[len('flashtex-host: '):])
            self.lines.put(l)
        self.lines.put(None)

    def settle_saves(self, quiet=1.0, limit=30.0):
        """Wait until no S0 save has been reported for `quiet` seconds."""
        end, n, since = time.time() + limit, self.saved, time.time()
        while time.time() < end and time.time() - since < quiet:
            time.sleep(0.1)
            if self.saved != n:
                n, since = self.saved, time.time()

    def stop(self):
        """Stop the host; its peak RSS in bytes (ru_maxrss: bytes on macOS, KiB on Linux)."""
        if self.p.returncode is not None:
            return None
        self.p.terminate()
        _, _, ru = os.wait4(self.p.pid, 0)
        self.p.returncode = -15
        if os.path.exists(self.sock):
            os.unlink(self.sock)
        return ru.ru_maxrss if sys.platform == 'darwin' else ru.ru_maxrss * 1024


def keys(eng, sock, work, args, out, timeout):
    """One dl3-keys connection; its JSON lines."""
    cmd = [f'{S}/to.sh', str(timeout), f'{eng}/dl3-keys', '--socket', sock, '--root', work, '--main', 'main.tex',
           '--output-dir', out_dir(work)] + args
    p = subprocess.run(cmd, capture_output=True, text=True)
    with open(out, 'a') as f:
        f.write(p.stdout)
    recs = [json.loads(l) for l in p.stdout.splitlines() if l.startswith('{')]
    if p.returncode != 0:
        raise RuntimeError(f'dl3-keys {" ".join(args)}: exit {p.returncode}: {p.stderr.strip()[-400:]}')
    return recs, p.stderr.strip()


def body_line(text, frac, given=None):
    """The byte offset inside the second word of the prose line about `frac` into the body (or of
    the 1-based line `given`)."""
    lines = text.split('\n')
    if given is not None:
        i = given - 1
    else:
        prose = [i for i, l in enumerate(lines) if len(l.split(' ')) > 40]
        i = prose[min(len(prose) - 1, int(len(prose) * frac))]
    off = sum(len(l) + 1 for l in lines[:i])
    return off + lines[i].index(' ', len(lines[i]) - len(lines[i].lstrip(' '))) + 3


def out_dir(work):
    """The output folder: beside the project for a real document, as the app has it (EngineV3Mirror: src, out);
    a host may treat a second pass differently when it is inside (#3190: given up inside, kept beside)."""
    return f'{work}-out' if os.path.basename(work) in REAL['docs'] else f'{work}/out'


def edit_lines(doc_dir):
    """A document's edit locations, when it gives them (`t7.json` next to its main.tex: {"lines":
    {"0.5": [LINE, PAGE], ...}}): beamer decks, whose frame bodies dl3-keys' prose-line search
    cannot place on a page (genbeamer.py). None: the search finds them."""
    p = f'{doc_dir}/t7.json'
    if not os.path.exists(p):
        return None
    return {float(k): tuple(v) for k, v in json.load(open(p))['lines'].items()}


def located(args, lines):
    """dl3-keys arguments with `--at F` replaced by the document's `--line N --page P` for the
    nearest fraction it gives (`edit_lines`)."""
    if lines is None or '--at' not in args:
        return args
    i = args.index('--at')
    line, page = lines[min(lines, key=lambda f: abs(f - float(args[i + 1])))]
    return args[:i] + ['--line', str(line), '--page', str(page)] + args[i + 2:]


def is_typing(name):
    """A continuous-typing phase (typing@Nms, and a real document's typing@50ms@SITE)."""
    return name.startswith(('typing@', 'stop@', 'words@'))


def real_phases(doc, sites=None):
    """A real document's phases: (name, dl3-keys arguments, kind) for each kind at each site
    (realdocs.json), in the file's order; `sites` keeps those only."""
    out = []
    for site, s in REAL['docs'][doc]['sites'].items():
        if sites and site not in sites:
            continue
        where = (['--line', str(s['line']), '--page', str(s['page'])] if 'line' in s else
                 ['--page', str(s['page'])] if 'page' in s else ['--at', str(s.get('at', 0.5))])
        where += ['--edit', s['edit']] if s.get('edit') else []
        # as the app compiles a trusted project: makeindex, bibtex, biber run, and each compile lasts
        # until their follow-ups settle (without them infdesc-x2 has no index: 1,140 pages, not 1,152)
        where += ['--external-tools', 'auto']
        kinds = [k for k in TYPED_KINDS if k[0].split('@')[0] in s['kinds']] if 'kinds' in s else REAL_KINDS
        for kind, args in kinds:
            out.append((kind.replace('@site', '@' + site), args + where, kind))
    return out


def phase_order(order, i, seed):
    """The in-body phases for the i-th document."""
    ph = list(BODY_PHASES)
    if order == 'rotate':
        k = i % len(ph)
        ph = ph[k:] + ph[:k]
    elif order == 'shuffle':
        random.Random(seed + i).shuffle(ph)
    return ph + TYPING_PHASES + [PREAMBLE]


def need_pdf(doc, host):
    """A first compile that a fatal error stopped leaves no PDF: every number after it is about less than the document."""
    if not (host.get('pdf') and os.path.isfile(host['pdf'])):
        raise RuntimeError(f"{doc}: the first compile left no PDF ({host.get('status')}, exit {host.get('exit_code')}, "
                           f"{host.get('pages')} pages; see {host.get('log')})")


def run_doc(a, eng, doc, out, i):
    """One document's phases and reopens. A harness failure (the host, dl3-keys) ends the
    document there: its result keeps the phases that ran, with the failure as `error`."""
    res = dict(doc=doc, phases={}, reopen=[], order=[])
    try:
        return run_phases(a, eng, doc, out, i, res)
    except RuntimeError as e:
        res['error'] = str(e)
        return res


def run_phases(a, eng, doc, out, i, res):
    src = f'{IB}/docs/{doc}/{docspec.edit_file(IB, doc)}'
    work = f'{IB}/t7-work/{doc}'
    s0 = f'{IB}/t7-work/s0-{doc}'
    sock = f'{IB}/t7-work/{doc}.sock'
    shutil.rmtree(work, ignore_errors=True)
    shutil.rmtree(s0, ignore_errors=True)
    shutil.rmtree(out_dir(work), ignore_errors=True)
    if doc in REAL['docs']:
        docspec.copy_as_app(IB, doc, work, out_dir(work),
                            {s.get('edit', 'main.tex') for n, s in REAL['docs'][doc]['sites'].items()
                             if not getattr(a, 'sites', None) or n in a.sites})
    else:
        os.makedirs(out_dir(work))
        docspec.copy(IB, doc, work)
    edit = docspec.edit_args(IB, doc)
    log = f'{out}/raw/{doc}.host-stderr'
    hostargs = a.host_args.split()
    lines = edit_lines(f'{IB}/docs/{doc}')
    if 'open' in a.phases and (doc in BOOKS or getattr(a, 'open_named', False)):
        res['open'] = cold_open(a, eng, doc, out, hostargs)
    real = doc in REAL['docs']
    if real:
        phases = real_phases(doc, getattr(a, 'sites', None))
        res['real'] = dict(target_ms=REAL['target_ms'], oracle_pages=REAL['docs'][doc].get('pages'),
                           gate=getattr(a, 'gate', 'wall'), pr_gate=REAL.get('pr_gate', {}))
    else:
        phases = [(n, x, n) for n, x in phase_order(a.order, i, a.seed)]
    # (the engine's trace, which tells dl3-keys when a compile has rejoined)
    h = Host(eng, sock, s0, log, hostargs, dict(FLASHTEX_INCR_DEBUG='1') if 'stop@site' in a.phases else {})
    res['host_startup'], res['host_ready_ms'] = h.startup, round(h.ready_ms, 1)
    rss = []
    try:
        for name, args, kind in phases:
            if kind not in a.phases:
                continue
            res['order'].append(name)
            n = STOP_KEYS if name.startswith('stop@') else WORDS_KEYS if name.startswith('words@') else a.preamble if name == 'preamble' else a.typing_keys if is_typing(name) else a.keys
            l0 = load1()
            t = time.time()
            # (a preamble edit goes into the main file; the others into a book's chapter)
            recs, err = keys(eng, sock, work, located([log if x == HOST_STDERR else x for x in args], lines) + (edit if name != 'preamble' and '--edit' not in args else []) +
                             ['--keys', str(n), '--gap-ms', str(a.gap_ms)],
                             f'{out}/raw/{doc}-{name}.jsonl', a.timeout)
            opens = [r for r in recs if 'open' in r]
            if 'open_ms' not in res and opens:
                res['open_ms'] = round(opens[0]['done_ms'], 1)
                res['pages'] = opens[-1]['host'].get('pages')
                if real:
                    need_pdf(doc, opens[0]['host'])
            res['phases'][name] = dict(keys=[r for r in recs if 'key' in r], where=err, load=[l0, load1()],
                                       wall_s=round(time.time() - t, 1))
            if is_typing(name):
                # (the compiles' DONEs come as lines of their own; the summary line counts the
                # keystrokes never painted)
                res['phases'][name]['dones'] = [r['done'] for r in recs if 'done' in r]
                res['phases'][name]['summary'] = next((r for r in recs if 'interval_ms' in r), {})
            print(f'  {doc} {name}: {len(res["phases"][name]["keys"])} keys, {time.time() - t:.1f} s, load {l0}->{load1()}',
                  flush=True)
        h.settle_saves()
    finally:
        rss.append(h.stop())
        res['killed_at_limit'] = h.killed_at_limit
        res['rss_peak'] = max((r for r in rss if r), default=None)
    # reopen: edit on disk, a new host from the persisted S0, page 1
    if a.reopen and 'reopen' in a.phases and not real:
        at = body_line(open(src).read(), 0.5, int(located(['--at', '0.5'], lines)[1]) if lines else None)
        ef = f'{work}/{docspec.edit_file(IB, doc)}'
        for k in range(a.reopen):
            text = open(ef).read()
            text = text[:at] + 'x' + text[at:] if k % 2 == 0 else text[:at] + text[at + 1:]
            open(ef, 'w').write(text)
            l0 = load1()
            h = Host(eng, sock, s0, log, hostargs)
            try:
                recs, _ = keys(eng, sock, work, ['--keys', '0'], f'{out}/raw/{doc}-reopen.jsonl', a.timeout)
                h.settle_saves(quiet=0.5)
            finally:
                rss.append(h.stop())
            first = recs[0] if recs else {}
            fp = first.get('first_page_ms')
            res['reopen'].append(dict(ready_ms=round(h.ready_ms, 1), first_page_ms=fp,
                                      cold_ms=None if fp is None else round(h.ready_ms + fp, 1),
                                      mode=first.get('host', {}).get('mode'), load=[l0, load1()]))
        print(f'  {doc} reopen: {[r["mode"] for r in res["reopen"]]}', flush=True)
    res['rss_peak'] = max((r for r in rss if r), default=None)
    return res


def cold_open(a, eng, doc, out, hostargs):
    """The document's first open as the app opens it (`dl3-coldopen`, coldopen.py's client): a
    fresh copy with no output files, a fresh host and S0 cache, one COMPILE with the external tools
    on (a trusted project), until the tools settle. A harness failure is the row's, not the run's."""
    work = f'{IB}/t7-work/open-{doc}'
    s0 = f'{IB}/t7-work/s0-open-{doc}'
    sock = f'{IB}/t7-work/open-{doc}.sock'
    shutil.rmtree(work, ignore_errors=True)
    shutil.rmtree(s0, ignore_errors=True)
    os.makedirs(f'{work}/out')
    os.makedirs(s0)
    docspec.copy(IB, doc, work)
    l0 = load1()
    h = Host(eng, sock, s0, f'{out}/raw/{doc}-open.host-stderr', hostargs)
    try:
        p = subprocess.run([f'{S}/to.sh', str(a.timeout), f'{eng}/dl3-coldopen', '--socket', sock, '--root', work,
                            '--main', 'main.tex', '--output-dir', f'{work}/out', '--external-tools', 'auto'],
                           capture_output=True, text=True)
    finally:
        rss = h.stop()
    lines = [l for l in p.stdout.splitlines() if l.startswith('{')]
    with open(f'{out}/raw/{doc}-open.jsonl', 'a') as fh:
        fh.write(p.stdout)
    shutil.rmtree(work, ignore_errors=True)
    shutil.rmtree(s0, ignore_errors=True)
    if p.returncode or not lines:
        print(f'  {doc} open: dl3-coldopen exit {p.returncode}', flush=True)
        return dict(error=f'dl3-coldopen exit {p.returncode}: {p.stderr.strip()[-300:]}', load=[l0, load1()])
    r = json.loads(lines[-1])
    mine = [d for d in r.get('dones', []) if d[0] == 1]
    o = dict(first_page_ms=r.get('first_page_ms'), all_seen_ms=r.get('all_seen_ms'), done_ms=r.get('done_ms'),
             pages=r.get('pages'), ready_ms=round(h.ready_ms, 1), rss=rss, load=[l0, load1()],
             modes=[m for d in mine for m in (d[4] or [])])
    print(f"  {doc} open: page 1 {f(o['first_page_ms'], 0)} ms, all seen {f(o['all_seen_ms'], 0)} ms, "
          f"DONE {f(o['done_ms'], 0)} ms, passes {o['modes']}", flush=True)
    return o


def off_cpu(host):
    """A compile's time to its first PAGE that its engine thread spent neither waiting for the engine
    (`queue`) nor running (`first_page_cpu`): descheduled, by load or a CPU quota. None if unknown."""
    st = host.get('stages') or {}
    fp, q, cpu = host.get('first_page_ms'), st.get('queue'), st.get('first_page_cpu')
    if fp is None or q is None or cpu is None:
        return None
    return max(0.0, fp - q - cpu)


def target_of(d, pre=False):
    """A row's target: a real document's (realdocs.json), else §1.2's host share or preamble row."""
    if d.get('real'):
        return float(d['real']['target_ms'])
    return TARGET['preamble' if pre else 'edit']


# A keystroke the typist (dl3-keys --interval-ms) sent more than this late after its due time:
# the client's clock slipped (lane BEAMER, 2026-11-01: on the hosted M1 the typist woke 100 ms and
# more late and sent keys in bursts, until it left macOS's background band).
LATE_MS = 5


def typing_row(d, name, ph):
    """A continuous-typing phase: each keystroke's time to the watched page from its own compile or a
    later one (what the user sees: dl3-keys --interval-ms), how many were not painted by their own
    compile, and what the painting compiles waited for (`queue`). Keystroke 0 is the warm-up."""
    dones = ph.get('dones', [])
    first = min((x['id'] for x in dones if 'id' in x), default=0)  # keystroke k is compile first + k
    by_id = {x['id']: x for x in dones if 'id' in x}
    ks = [k for k in ph['keys'] if k.get('key', 0) >= 1]
    unpainted = (ph.get('summary') or {}).get('unpainted', 0)
    n = len(ks) + unpainted - (1 if unpainted and not any(k.get('key') == 0 for k in ph['keys']) else 0)
    lat = [k['edited_page_ms'] for k in ks if k.get('edited_page_ms') is not None]
    own = sum(1 for k in ks if k.get('by') == first + k['key'])
    # keystrokes the client sent late (dl3-keys' `sent_late_ms`): a burst of keys sent together
    # supersedes all but its last, whatever the host does
    late = sum(1 for k in ks if (k.get('sent_late_ms') or 0) > LATE_MS)
    painters = [by_id[k['by']] for k in ks if k.get('by') in by_id]
    queue = [x['stages']['queue'] for x in painters
             if isinstance((x.get('stages') or {}).get('queue'), (int, float))]
    return dict(doc=d['doc'], edit=name, metric='edited page (host share), typing', target=target_of(d),
                gated=True, n=n, **real_fields(d), missing=n - len(lat), ms=stats(lat), not_own=len(ks) - own,
                sent_late=late, **typed_fields(d, name, ph, dones, first),
                queue=stats(queue), off_cpu=stats([x for x in map(off_cpu, painters) if x is not None]),
                cancelled=sum(1 for x in dones if x.get('status') == 'cancelled'),
                load=ph['load'], pages=d.get('pages'), rss=d.get('rss_peak'))


def typed_fields(d, name, ph, dones, first):
    """stop@SITE and words@burst@SITE: the pages each compile after the first re-typeset (the first may find
    the place cold) and the site's known miss; for stop@, how many compiles were stopped after they had
    rejoined the old run; for words@burst@, how many pages each one the next key stopped had typeset past the
    edited page (that key was sent as soon as the compile brought a page). A row is for its last count."""
    if not name.startswith(('stop@', 'words@')):
        return {}
    site = REAL['docs'].get(d['doc'], {}).get('sites', {}).get(name.rpartition('@')[2], {})
    later = [x for x in dones if x.get('id') != first and x.get('rerun_pages') is not None]
    stopped = [x for x in later if x.get('status') == 'cancelled']
    out = dict(after_first=[x['rerun_pages'] for x in later], known_strays=site.get('known_strays', 0))
    if name.startswith('stop@'):
        return dict(out, stopped_rejoined=sum(1 for x in stopped if x.get('converged_at') is not None))
    page = ph['summary']['edited_page']  # (0-based; `restart_page` counts the pages before the restart point)
    return dict(out, past_edit=[max(0, x['restart_page'] + x['typeset_pages'] - page - 1) for x in stopped])


def real_fields(d, hosts=()):
    """A real document's row fields: the oracle's page count, the gate profile (`wall`: the target;
    `hosted`: realdocs.json's `pr_gate`), and per keystroke the pages re-typeset and the engine
    thread's instructions from the compile's start to the edited page (DONE's `rerun_pages`,
    `stages.to_edited_instr_k`, gated; and, reported only, `stages.edited_instr_k`, the
    typesetting's share)."""
    if not d.get('real'):
        return {}
    def instr_m(key):
        return [x['stages'][key] / 1e3 for x in hosts
                if isinstance((x.get('stages') or {}).get(key), (int, float))]
    instr = instr_m('edited_instr_k')
    out = dict(real=True, oracle_pages=d['real'].get('oracle_pages'), gate=d['real'].get('gate', 'wall'),
               pr_gate=REAL.get('pr_gate') or d['real'].get('pr_gate', {}))  # (the budgets in force now)
    if hosts:  # (a letter@ row: one DONE per keystroke; a typing@ row's compiles are superseded)
        out.update(rerun_pages=stats([x['rerun_pages'] if x.get('rerun_pages') is not None else x.get('typeset_pages') or 0
                                      for x in hosts]),
                   # (reported, not gated: the typesetting's share)
                   edited_instr_m=stats(instr),
                   # (gated: from the compile's start, the find phase and the restore included;
                   # hosts before `stages.to_edited_instr_k` have none)
                   to_edited_instr_m=stats(instr_m('to_edited_instr_k')))
    return out


def gated_stat(m):
    """('p95', value), or ('max', value) for fewer than SMALL_N samples."""
    return ('p95', m['p95']) if m['n'] >= SMALL_N else ('max', m['max'])


def summarise(raw):
    """Rows from the per-document results (the first keystroke of each phase and the first reopen
    are warm-ups and are left out)."""
    rows = []
    for d in raw:
        for name, ph in d['phases'].items():
            if is_typing(name):
                rows.append(typing_row(d, name, ph))
                continue
            ks = ph['keys'][1:]
            pre = name == 'preamble'
            v = [k['first_page_ms'] if pre else k['edited_page_ms'] for k in ks]
            got = [x for x in v if x is not None]
            hosts = [k.get('host', {}) for k in ks]
            rows.append(dict(
                doc=d['doc'], edit=name, metric='first visible page' if pre else 'edited page (host share)',
                target=target_of(d, pre), gated=True, n=len(ks), missing=len(v) - len(got), **real_fields(d, hosts),
                ms=stats(got),
                first_page=stats([k['first_page_ms'] for k in ks if k.get('first_page_ms') is not None]),
                done=stats([k['done_ms'] for k in ks if 'done_ms' in k]),
                converged=sum(1 for x in hosts if x.get('converged_at') is not None),
                typeset_pages=stats([x.get('typeset_pages') or 0 for x in hosts]),
                later_pages=stats([k.get('later_pages', 0) for k in ks]),
                stale_unmarked=sum(1 for k in ks if k.get('later_pages') and not k.get('stale_marked')),
                incomplete=sum(1 for k in ks if k.get('complete') is not True),
                modes=sorted({x.get('mode') for x in hosts if x.get('mode')}),
                status=sorted({x.get('status') for x in hosts if x.get('status')}),
                off_cpu=stats([x for x in map(off_cpu, hosts) if x is not None]),
                load=ph['load'], pages=d.get('pages'), rss=d.get('rss_peak')))
        op = d.get('open')
        if op is not None:
            for kind, key, target in OPEN_ROWS:
                v = [op[key]] if op.get(key) is not None else []
                rows.append(dict(doc=d['doc'], edit=kind, metric='open (COMPILE written -> PAGE read)',
                                 target=target, gated=False, n=1,
                                 missing=1 - len(v), ms=stats(v), modes=sorted(set(op.get('modes', []))),
                                 load=op['load'], pages=op.get('pages'), rss=op.get('rss')))
        ro = d.get('reopen', [])[1:]
        if ro:
            for kind, key in ((REOPEN_COLD, 'cold_ms'), (REOPEN_WARM, 'first_page_ms')):
                v = [r[key] for r in ro if r[key] is not None]
                rows.append(dict(doc=d['doc'], edit=kind, metric='first visible page', target=REOPEN_APP_TARGET,
                                 gated=False, n=len(ro), missing=len(ro) - len(v), ms=stats(v),
                                 modes=sorted({r['mode'] for r in ro if r['mode']}),
                                 load=[min(r['load'][0] for r in ro), max(r['load'][1] for r in ro)],
                                 pages=d.get('pages'), rss=d.get('rss_peak')))
    return rows


def verdict(rows, baseline):
    """The gated misses; sets each row's `why`, `pass`, `stat`. Rows the baseline lacks get a
    `warning`."""
    fails = []
    for r in rows:
        tag = f"{r['doc']} {r['edit']}"
        why = []
        if r['missing']:
            why.append(f"{r['missing']} of {r['n']} without the watched page")
        if not r['n']:
            why.append('no samples')
        if 'after_first' in r:
            strays = [p for p in r['after_first'] if p > STRAY_PAGES]
            said = f"{len(strays)} of {len(r['after_first'])} compiles after the first re-typeset over {STRAY_PAGES} pages ({strays})"
            if len(strays) > r['known_strays']:
                why.append(said + ': typing here goes back, or never rejoins the old run')
            elif strays:
                r['warning'] = f"KNOWN MISS: {said}; fails past {r['known_strays']}"
            if r.get('stopped_rejoined') == 0:
                why.append('no compile was stopped after it had rejoined the old run: the row tested nothing')
        if 'past_edit' in r:
            over = [p for p in r['past_edit'] if p > PAST_EDIT]
            if over:
                why.append(f"{len(over)} of {len(r['past_edit'])} compiles went on over {PAST_EDIT} page past the edited one ({over}) "
                           'while a key waited')
            if not r['past_edit']:
                why.append('no compile was stopped by the next key: the row tested nothing')
        name, val = gated_stat(r['ms'])
        r['stat'] = name
        hosted = r.get('real') and r.get('gate') in ('hosted', 'counted')
        if hosted:
            # the PR CI's profile (realdocs.json pr_gate): no wall clock, which a shared 3-vCPU VM makes
            # noise; what the host did instead, the same on any machine
            g = r.get('pr_gate', {})
            rp, ins = (r.get('rerun_pages') or {}).get('max'), (r.get('to_edited_instr_m') or {}).get('max')
            if 'rerun_pages' in r and rp is not None and rp > g.get('rerun_pages_max', 3):
                why.append(f"re-typeset up to {rp} pages > {g.get('rerun_pages_max', 3)} (no convergence near the edit)")
            # the engine thread's instructions from the compile's start to the edited page
            # (stages.to_edited_instr_k: the find, a revalidation's window, the restore and the
            # typesetting), which load and clock speed do not move
            if 'to_edited_instr_m' in r and g.get('to_edited_instr_m_max') and r['n']:
                if ins is None and r.get('gate') == 'counted':
                    # (ci.yml's real-doc-instr: a self-hosted Mac, which has the counters)
                    why.append('no instruction count on this machine (stages.to_edited_instr_k), '
                               'which --gate counted requires')
                elif ins is None:
                    # a machine without thread PMU counters (a hosted VM): reported, not gated
                    r['warning'] = 'no instruction count on this machine (stages.to_edited_instr_k): not gated'
                elif ins > g['to_edited_instr_m_max']:
                    why.append(f"up to {ins:.0f} M instructions from the compile's start to the edited page "
                               f"> {g['to_edited_instr_m_max']} M")
        elif 'after_first' not in r and val is not None and r['target'] is not None and val > r['target']:
            why.append(f"{name} {val:.1f} ms > {r['target']:.0f} ms")
        # (the hosted profile gates only what load does not move: whether a key 150 ms after the
        # last is painted by its own compile depends on the machine's speed and load; on an M5 Pro
        # at load 160, 2 of 15 were not, lane GATES 2026-11-01. Reported there, not gated)
        typing_why = []
        if r.get('not_own'):
            typing_why.append(f"{r['not_own']} of {r['n']} keystrokes not painted by their own compile")
        if r.get('sent_late'):
            typing_why.append(f"{r['sent_late']} of {r['n']} keystrokes sent over {LATE_MS} ms late by the client "
                              "(its clock, not the host: a harness fault)")
        if (hosted or 'after_first' in r) and typing_why:
            r['warning'] = '; '.join(filter(None, [r.get('warning'), '; '.join(typing_why) + ' (wall clock: reported, not gated)']))
        else:
            why += typing_why
        if r.get('stale_unmarked'):
            why.append(f"{r['stale_unmarked']} compiles refreshed later pages without marking them stale")
        if r.get('incomplete'):
            why.append(f"{r['incomplete']} compiles ended without all pages current")
        if r.get('real') and r.get('oracle_pages') and r.get('pages') != r['oracle_pages']:
            # reported, not gated: a parity question (T4's), not a latency one
            r['warning'] = f"{r.get('pages')} pages, the oracle {r['oracle_pages']}"
        if r.get('modes') and r['edit'].startswith('reopen') and r['modes'] != ['open']:
            why.append(f"reopen modes {r['modes']} (expected open: from S0)")
        if baseline is not None and 'converged' in r and r['n'] and not r.get('real'):
            b = baseline.get(tag)
            if b is None:
                r['warning'] = 'no baseline row'
            else:
                rate, brate = r['converged'] / r['n'], b['converged_rate']
                if rate < brate - CONV_TOL:
                    why.append(f'convergence {rate:.2f} < baseline {brate:.2f}')
                bp = b['typeset_pages_p50']
                if r['typeset_pages']['p50'] is not None and r['typeset_pages']['p50'] > bp * BG_TOL[0] + BG_TOL[1]:
                    why.append(f"re-typeset pages p50 {r['typeset_pages']['p50']} > baseline {bp}")
        r['why'] = why
        r['pass'] = not why
        if why and r['gated']:
            fails.append(f'{tag}: ' + '; '.join(why))
    return fails


def f(x, nd=1):
    return '-' if x is None else (f'{x:.{nd}f}' if isinstance(x, float) else str(x))


def table(rows, issues):
    ref = ('**NON-REFERENCE run**: ' + '; '.join(issues)) if issues else 'Reference run.'
    out = [ref, '',
           '| doc | pages | edit | n | ms p50 / p95 / max | gated on | target | first changed page p95 | DONE p95 ms '
           '| off-CPU p95 ms | converged | re-typeset pages p50 / max | host RSS peak | load1 | verdict |',
           '|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|']
    for r in rows:
        m = r['ms']
        conv = f"{r['converged']}/{r['n']}" if 'converged' in r else '-'
        tp = f"{f(r['typeset_pages']['p50'])} / {f(r['typeset_pages']['max'])}" if 'typeset_pages' in r else '-'
        fp = f(r['first_page']['p95']) if 'first_page' in r else '-'
        dn = f(r['done']['p95']) if 'done' in r and r['done']['n'] else '-'
        rss = f"{r['rss'] / 2**20:.0f} MB" if r.get('rss') else '-'
        off = f(r['off_cpu']['p95']) if r.get('off_cpu') and r['off_cpu']['n'] else '-'
        if r['gated']:
            v = 'PASS' if r['pass'] else 'MISS: ' + '; '.join(r['why'])
            tgt = f"{r['target']:.0f}"
        else:
            v = 'report-only' + ('' if r['pass'] else ': ' + '; '.join(r['why']))
            tgt = '-' if r['target'] is None else f"({r['target']:.0f}{', app' if r['edit'].startswith('reopen') else ''})"
        if r.get('warning'):
            v += f" ({r['warning']})"
        out.append(f"| {r['doc']} | {f(r.get('pages'))} | {r['edit']} | {r['n']} | {f(m['p50'])} / {f(m['p95'])} / {f(m['max'])} "
                   f"| {r.get('stat', '-')} | {tgt} | {fp} | {dn} | {off} | {conv} | {tp} | {rss} | {r['load'][0]}-{r['load'][1]} | {v} |")
    out.append("\nms: COMPILE written to the watched page's PAGE frame read on the socket (preamble, reopen: page 1; "
               "open: page 1, every page of the final count, DONE with the tools settled); "
               'typing@: the keystroke sent to the watched page from its own compile or a later one. '
               "off-CPU: of the host's time to that page, what its engine thread spent descheduled (wall minus "
               'queue minus thread CPU): load or a CPU quota, not the engine. '
               f'The first sample of each phase is a warm-up, left out; rows with n < {SMALL_N} are gated on their '
               'maximum. No noise margin: a row passes only when it meets its target.')
    return '\n'.join(out)


def baseline_of(rows):
    return {f"{r['doc']} {r['edit']}": dict(converged_rate=round(r['converged'] / r['n'], 3),
                                            typeset_pages_p50=r['typeset_pages']['p50'])
            for r in rows if 'converged' in r and r['n'] and not r.get('real')}


def report(summ, baseline, max_load, require_reference):
    """Evaluate a summary (fresh or `--check`): print the table and the verdict; the exit code."""
    rows = summarise(summ.get('raw', []))
    fails = verdict(rows, baseline)
    issues = reference_issues(summ, rows, max_load)
    t = table(rows, issues)
    print(t)
    warn = [f"{r['doc']} {r['edit']}: {r['warning']}" for r in rows if r.get('warning')]
    for w in warn:
        print(f'warning: {w}')
    gated = sum(1 for r in rows if r['gated'])
    ref = 'NON-REFERENCE (' + '; '.join(issues) + ')' if issues else 'reference'
    head = (f'{len(fails)} MISSES' if fails else 'INCOMPLETE (harness error), no miss so far' if summ.get('error')
            else 'NOTHING GATED' if not gated else 'PASS')
    print(f'\nT7: {head} ({gated - len(fails)} of {gated} gated rows pass; {ref} run)')
    for x in fails:
        print('  ' + x)
    if summ.get('error'):
        print(f"T7: HARNESS ERROR: {summ['error']}")
    code = 2 if summ.get('error') else 1 if fails else 3 if (issues and require_reference) else 0
    return code, rows, fails, issues, t


def main():
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('--engine', default='t7')
    ap.add_argument('--build', action='store_true', help='cargo build --release, mkeng.sh, mkdocs.py')
    ap.add_argument('--docs')
    ap.add_argument('--phases', help='comma list of ' + ','.join(PHASE_NAMES) + '; default all but stop@site, whose trace costs the other rows time')
    ap.add_argument('--keys', type=int, help='keystrokes per in-body phase, forced even (default 20)')
    ap.add_argument('--typing-keys', type=int, help='keystrokes per typing@ phase, forced to a multiple of 4 (default 40)')
    ap.add_argument('--preamble', type=int, help='preamble edits, forced even (default 14)')
    ap.add_argument('--reopen', type=int, help='reopens (default 13)')
    ap.add_argument('--gap-ms', type=int, default=300)
    ap.add_argument('--order', choices=['fixed', 'rotate', 'shuffle'], default='rotate')
    ap.add_argument('--seed', type=int, default=7)
    ap.add_argument('--timeout', type=int, default=3600, help='per dl3-keys connection, s')
    ap.add_argument('--host-args', default='')
    ap.add_argument('--sites', help="a real document's sites to type at (realdocs.json), comma list; default all")
    ap.add_argument('--gate', choices=['wall', 'hosted', 'counted'], default='wall',
                    help="real documents' gate: wall (the ms target), hosted (realdocs.json pr_gate: "
                         "re-typeset pages, instructions from the compile's start to the edited page where "
                         "the machine counts them, every key its own compile) or counted (hosted, and a "
                         "machine without instruction counts misses)")
    ap.add_argument('--limit-gb', type=float, default=0.0,
                    help="kill a host whose resident memory passes this (mem_gate.sh); 0: no limit")
    ap.add_argument('--out')
    ap.add_argument('--baseline', default=os.path.join(S, 't7-baseline.json'))
    ap.add_argument('--write-baseline')
    ap.add_argument('--max-load', type=float, help='load1 above this makes a run non-reference (default: half the cores)')
    ap.add_argument('--require-reference', action='store_true', help='a non-reference run that passes exits 3')
    ap.add_argument('--wait-load', type=float, help='wait until the 1-minute load is below this')
    ap.add_argument('--wait-max', type=int, default=1800)
    ap.add_argument('--quick', action='store_true', help='defaults plain-10,full-100; 8 keys, 2 preamble, 3 reopen')
    ap.add_argument('--check', help='re-evaluate an existing summary.json')
    a = ap.parse_args()
    global LIMIT_GB
    LIMIT_GB = a.limit_gb
    baseline = json.load(open(a.baseline)) if a.baseline and os.path.exists(a.baseline) else None
    if a.check:
        summ = json.load(open(a.check))
        return report(summ, baseline, a.max_load, a.require_reference)[0]
    quick = dict(docs='plain-10,full-100', keys=8, typing_keys=16, preamble=2, reopen=3)
    full = dict(docs=','.join(DOCS), keys=20, typing_keys=40, preamble=14, reopen=13)
    for k, v in (quick if a.quick else full).items():
        if getattr(a, k) is None:
            setattr(a, k, v)
    a.keys += a.keys % 2  # every edit undone: the next phase sees the document unchanged
    a.typing_keys += -a.typing_keys % 4  # (the typist's cycle: dl3-keys --interval-ms)
    a.preamble += a.preamble % 2  # and the S0 left behind is the document's own
    eng = f'{IB}/{a.engine}'
    out = a.out or f'{IB}/t7/{time.strftime("%Y%m%dT%H%M%S")}'
    os.makedirs(f'{out}/raw', exist_ok=True)
    error = None
    a.open_named = a.phases is not None and 'open' in [p.strip() for p in a.phases.split(',')]
    a.phases = [p for p in PHASE_NAMES if p != 'stop@site'] if a.phases is None else [p.strip() for p in a.phases.split(',') if p.strip()]
    a.sites = [x.strip() for x in a.sites.split(',') if x.strip()] if a.sites else None
    bad = [p for p in a.phases if p not in PHASE_NAMES]
    if bad or not a.phases:
        error = f'unknown or empty --phases {bad or a.phases}; known: {",".join(PHASE_NAMES)}'
    docs = [d.strip() for d in a.docs.split(',') if d.strip()]
    known = set(DOCS) | set(BOOKS) | set(REAL['docs']) | (set(os.listdir(f'{IB}/docs')) if os.path.isdir(f'{IB}/docs') else set())
    if not error and (not docs or [d for d in docs if d not in known]):
        error = f'unknown or empty --docs {[d for d in docs if d not in known] or docs}; known: {",".join(sorted(known))}'
    env_lines = [f'start {time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())} {uptime()}',
                 run(['uname', '-srm']).strip()]
    if sys.platform == 'darwin':
        env_lines.append(run(['sysctl', '-n', 'machdep.cpu.brand_string', 'hw.ncpu', 'hw.memsize']).replace('\n', ' ').strip())
    raw = []
    power = dict(before=None, after=None)
    if not error:
        if a.build:
            jobs = os.environ.get('CARGO_BUILD_JOBS', '6')
            b = subprocess.run(['cargo', 'build', '--release', '-p', 'flashtex-engine', '-p', 'flashtex-display-list'], cwd=W,
                               env=dict(os.environ, CARGO_BUILD_JOBS=jobs))
            if b.returncode or subprocess.run([f'{S}/mkeng.sh', a.engine], cwd=W).returncode:
                error = 'build failed'
        if not error and any(d in DOCS for d in docs) and \
                not all(os.path.exists(f'{IB}/docs/{d}/main.tex') for d in ('full-1000', 'beamer-30')):
            subprocess.run([sys.executable, f'{S}/mkdocs.py'], check=True)
        books = [d for d in docs if d in BOOKS and d not in REAL['docs']]
        if not error and books:
            subprocess.run([sys.executable, f'{S}/mkbook.py'] + books, check=True)
        reals = [d for d in docs if d in REAL['docs']]
        if not error and reals:
            subprocess.run([sys.executable, f'{S}/mkreal.py'] + reals, check=True)
        for need in ('flashtex-host', 'dl3-keys', 'pdftex.pool'):
            if not error and not os.path.exists(f'{eng}/{need}'):
                error = f'{eng}/{need} missing (run with --build, or mkeng.sh {a.engine})'
    if not error:
        env_lines.append(f'engine {eng} HEAD {open(f"{eng}/HEAD").read().strip() if os.path.exists(f"{eng}/HEAD") else "?"}; '
                         f'checkout {run(["git", "-C", W, "rev-parse", "--short", "HEAD"]).strip()}')
        if a.wait_load:
            end = time.time() + a.wait_max
            while load1() >= a.wait_load and time.time() < end:
                time.sleep(15)
            env_lines.append(f'waited for load1 < {a.wait_load}: now {load1()}')
        if sys.platform == 'darwin':
            # no idle sleep while measuring (a sleeping Mac stops the clock the keystrokes are timed by)
            subprocess.Popen(['caffeinate', '-i', '-w', str(os.getpid())])
        power['before'] = power_state()
        if power['before'].get('low_power_mode'):
            print('t7: WARNING: macOS Low Power Mode is on: a non-reference run', file=sys.stderr)
        os.makedirs(f'{IB}/t7-work', exist_ok=True)
        # A harness failure in one document ends that document only: the phases it ran are
        # summarised, the other documents (each its own host) still run, and the run exits 2.
        errors = []
        for i, doc in enumerate(docs):
            print(f'{doc}:', flush=True)
            res = run_doc(a, eng, doc, out, i)
            raw.append(res)
            if res.get('error'):
                errors.append(f"{doc}: {res['error']}")
                print(f"t7: {doc}: {res['error']} (the phases it ran are summarised)", file=sys.stderr)
        error = '; '.join(errors) or None
        power['after'] = power_state()
    env_lines.append(f'end {time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())} {uptime()}')
    open(f'{out}/environment.txt', 'w').write('\n'.join(env_lines) + '\n')
    summ = dict(environment=env_lines, power=power, args=dict(vars(a)), raw=raw, error=error)
    print('\n'.join(env_lines))
    code, rows, fails, issues, t = report(summ, baseline, a.max_load, a.require_reference)
    summ.update(rows=rows, fails=fails, reference_issues=issues)
    json.dump(summ, open(f'{out}/summary.json', 'w'), indent=1)
    open(f'{out}/table.md', 'w').write(t + '\n')
    if a.write_baseline and not error:
        json.dump(baseline_of(rows), open(a.write_baseline, 'w'), indent=1, sort_keys=True)
    print(f'output: {out}')
    return code


if __name__ == '__main__':
    sys.exit(main())
