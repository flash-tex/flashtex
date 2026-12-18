#!/usr/bin/env python3
"""sweeps.py: the soundness sweeps of gates.sh, cut into shards for GitHub-hosted runners
(.github/workflows/sweeps.yml, lane CI-SWEEPS-HOSTED).

A sweep is a list of runs of soundness.py (or dlspan.py, readers.py) over documents. Each run of
soundness.py over one document is independent of the others: soundness.py seeds each document's
edits from its name alone (crc32), so `--only DOC` gives that document exactly the edits the whole
sweep gives it. A unit is one (run, document) pair; a shard is a set of units of any gates, run J
at a time. Shards are packed from measured unit costs (sweeps-costs.json, `costs` below) so that
each takes about --target minutes; readers.py, which is timing-dependent, gets a shard of its own.

The run definitions (GATES) mirror gates.sh's sweeps; change both together.

  sweeps.py gates                              the gate names, in gates.sh's order
  sweeps.py plan  --tree T [--gates G,..] [--side S --sha X] [--target MIN] [-j J] [--detail F]
                                               the shards, as JSON (the workflow's matrix); F gets
                                               each shard's unit keys
  sweeps.py run   --tree T [--gates G,..] --shard K/N --out DIR [-j J]
                                               one shard of the plan with the same arguments:
                                               INCR_BENCH_DIR must hold the engine `gates` and
                                               fmt-gates (gates.sh's build step); writes
                                               DIR/result.json and the raw records
  sweeps.py summary DIR... [--plan F]... [--md F] [--json F]
                                               one table of every result.json under DIR; exit 1
                                               if a gate of side `ref` has a bad, wrong or failed
                                               unit, or a unit of the plan did not report
  sweeps.py costs DIR...                       measured unit seconds, as sweeps-costs.json

T is the checkout under test: its soundness.py, incr_bench.py, edits.py, dlspan.py, readers.py,
generators and fixtures are the ones run. The engine is the one built from it.
"""
import argparse
import concurrent.futures
import glob
import json
import math
import os
import resource
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
COSTS = os.path.join(HERE, 'sweeps-costs.json')
ENGINE = 'gates'  # gates.sh's engine name under INCR_BENCH_DIR

KD = 'replace,insert,sentence,section,label,ref,unlabel'  # sweep D's interleaved kinds
BUDGET = '--budget 4194304'
TIMED = '--timed 0.0002'
LINES = 'newline,split,join'
BIG = ('plain-120', 'full-100')
REFS = ('refs-30', 'refs-120', 'full-100')
# READ-REVALIDATE: an `\include` book (genincbook.py), edits in a chapter (soundness.py `DIR:DOC:EDIT`)
BOOK = ('book-inc',)
EDIT = {'book-inc': 'ch03.tex'}
VOL = ('vol-closed', 'vol-open')
# sound-xdoc's documents, in the order one host serves them (xdoc.py: a docs/ name, rw:FIXTURE or
# xdoc:NAME): a pair that loads two fonts in the two orders (a font number is another face in each:
# with fonts keyed by number the gate fails, measured), a T7 subset, the beamer decks and the
# fixtures whose calls BOX-MEMO replays
XDOC = ('xdoc:fonts-ab', 'xdoc:fonts-ba', 'plain-10', 'full-10', 'full-100', 'beamer-5', 'beamer-30', 'rw:beamer-madrid', 'rw:beamer-overlays',
        'rw:beamer-blocks-columns', 'rw:framed-tikz-theorems', 'rw:tikzcd-shaded-notes', 'rw:siunitx-tables')
# the documents of XDOC that must each replay an entry another document recorded (xdoc.py
# --need-xdoc): the run's total alone let one document's replays stand for the others'. Measured
# (sweeps run 41490502698, verify, 2026-11-02): of the 13 only these four replayed another
# document's entry (122, 50, 3 and 6 checks); the others' counts are reported, not gated
XDOC_NEED = ('full-100', 'rw:beamer-madrid', 'rw:beamer-overlays', 'rw:beamer-blocks-columns')
# the preamble kinds (edits.py: PREAMBLE-FAST's restarts before S0, PREAMBLE-MIDLINE's in the middle
# of the line after a package)
PRE = ('pre_title,pre_author,pre_newcommand,pre_setlength,pre_usepackage,pre_nopackage,pre_option,'
       'pre_after_package')


def S(tag, trials, extras=(), fixtures=True, kinds=None, interleave=False, host=None, toggle=False,
      allow_no_trials=False, first_open=False, env=None):
    """One soundness.py run (gates.sh: `soundness.py gates ...`); `env`: more environment for it."""
    return dict(tool='soundness', tag=tag, trials=trials, extras=list(extras), fixtures=fixtures,
                kinds=kinds, interleave=interleave, host=host, toggle=toggle,
                allow_no_trials=allow_no_trials, first_open=first_open, env=env or {})


def X(tag, docs, rounds=2, edits=2, estimate=300, need=()):
    """One xdoc.py run: one host serves DOCS in turn, ROUNDS times round, EDITS edits (and their
    reverts) a visit, every compile against from-scratch runs; ESTIMATE: seconds, until measured;
    NEED: the documents that must each replay another document's entry."""
    return dict(tool='xdoc', tag=tag, docs=list(docs), rounds=rounds, edits=edits, estimate=estimate,
                need=list(need))


def SPAN(doc, edits, seed, frac=None, kinds=None, eol=None):
    """One dlspan.py run (gates.sh's run_span)."""
    tag = f'{doc}-s{seed}' + (f'-{eol}' if eol else '')
    return dict(tool='span', tag=tag, doc=doc, edits=edits, seed=seed, frac=frac, kinds=kinds, eol=eol)


GATES = {
    'sound-a': [S('a', 50, BIG + BOOK)],
    'sound-budget': [S('budget', 20, BIG, host=BUDGET)],
    'sound-budget-d': [S('budget-d', 8, REFS, kinds=KD, interleave=True, host=BUDGET)],
    'sound-timed': [S('timed', 10, host=TIMED)],
    'sound-vol': [S('vol-timed', 20, VOL, fixtures=False, host=TIMED),
                  S('vol', 20, VOL, fixtures=False),
                  S('vol-d', 12, VOL, fixtures=False, kinds=KD, interleave=True)],
    'sound-lookup': [S('lookup', 30, ('lookup',), fixtures=False, kinds='replace,insert,delete,sentence', toggle=True),
                     S('lookup-d', 12, ('lookup',), fixtures=False, kinds='replace,insert,delete,sentence',
                       interleave=True, toggle=True)],
    'sound-lines': [S('lines', 20, BIG, kinds=LINES, allow_no_trials=True),
                    S('lines-timed', 10, kinds=LINES, host=TIMED, allow_no_trials=True),
                    S('lines-d', 8, BIG, kinds=LINES + ',replace,sentence', interleave=True, allow_no_trials=True)],
    'span': [SPAN('plain-10', 15, 1), SPAN('plain-10', 15, 2), SPAN('plain-10', 15, 3),
             SPAN('plain-120', 12, 1, 0.85), SPAN('plain-120', 12, 2, 0.3),
             SPAN('full-10', 15, 1), SPAN('full-10', 15, 2), SPAN('full-10', 15, 3),
             SPAN('full-100', 10, 1, 0.85),
             SPAN('plain-120', 12, 4, 0.3, 'letter,newline,split'),
             SPAN('full-100', 10, 4, 0.3, 'letter,newline,split'),
             SPAN('plain-120', 12, 5, 0.3, 'letter,newline,split', 'cr'),
             SPAN('full-100', 10, 5, 0.3, 'letter,newline,split,wedge', 'mixed')],
    # readers.py (#1613): run when the tree under test has it
    'readers': [dict(tool='readers', tag='readers')],
    'sound-c': [S('c', 20, REFS + BOOK, kinds='sentence,section,label,ref,cite,footnote,unlabel,unsection')],
    # FLASHTEX_SWEEP_STOP_PREPARE: the host's preparations after each compile are stopped part way
    # (host/tools.rs), so the restores take stopped preparations (arena::PartPrep)
    'sound-d': [S('d', 12, REFS + BOOK, kinds=KD, interleave=True, env={'FLASHTEX_SWEEP_STOP_PREPARE': '2'})],
    # lane COLD-OPEN: interleaved edits interrupting a first compile (no .aux) in its first pass
    # PREAMBLE-FAST / PREAMBLE-MIDLINE: preamble edits, then interleaved with letters
    'sound-pre': [S('pre', 8, ('full-100', 'full-100t', 'refs-30'), kinds=PRE, allow_no_trials=True),
                  S('pre-d', 6, ('full-100', 'full-100t', 'refs-30'), kinds=PRE + ',replace,insert', interleave=True,
                    allow_no_trials=True)],
    'sound-first': [S('first', 10, ('refs-30', 'full-100'), kinds='replace,insert,sentence,section,label,ref',
                      interleave=True, first_open=True)],
    # lane REVIEW-BOXMEMO: one host, so one BOX-MEMO store, serves several documents in turn, twice
    # round: a key part that held for one document and not for the next (a font by its number, the
    # job name, a name a recording prints) gives a wrong page only here (xdoc.py)
    'sound-xdoc': [X('xdoc', XDOC, need=XDOC_NEED)],
}

# Seconds per unit with no measurement in sweeps-costs.json (a new fixture or run): per trial (an
# edit and its revert, each verified), by document; interleaved trials compile twice. Rough, from
# the first hosted runs (2026-10-06: a small fixture ~0.3 s a trial, beamer ~3.5 s, full-100 ~3.5 s).
PER_TRIAL = {'plain-120': 4, 'full-100': 4, 'full-100t': 4, 'book-inc': 3, 'refs-120': 4, 'refs-30': 2, 'lookup': 2,
             'vol-closed': 1, 'vol-open': 1}
SPAN_PER_EDIT = {'plain-10': 2, 'full-10': 3, 'plain-120': 10, 'full-100': 12}


def fixtures(tree):
    """soundness.py's fixtures(): the documents a sweep without --no-fixtures runs."""
    out = []
    for tier in ('fixtures/real-world', 'fixtures/divergence-probes'):
        base = os.path.join(tree, tier)
        if not os.path.isdir(base):
            continue
        for name in sorted(os.listdir(base)):
            d = os.path.join(base, name)
            if not os.path.isdir(d):
                continue
            texs = [f for f in os.listdir(d) if f.endswith('.tex')]
            if 'main.tex' in texs or len(texs) == 1:
                out.append(name)
    return out


def units(tree, gate):
    """The units of GATE: dicts with a stable key."""
    out = []
    for run in GATES[gate]:
        if run['tool'] == 'soundness':
            docs = list(run['extras']) + (fixtures(tree) if run['fixtures'] else [])
            for doc in docs:
                out.append(dict(run, doc=doc, extra=doc in run['extras'], key=f"{gate}|{run['tag']}|{doc}"))
        elif run['tool'] == 'span':
            out.append(dict(run, key=f"{gate}|{run['tag']}|{run['doc']}"))
        else:
            out.append(dict(run, doc='-', key=f"{gate}|{run['tag']}|-"))
    return out


# BOX-MEMO's verify mode (FLASHTEX_SWEEP_BOXMEMO=verify): each cold reference compile runs the full
# verifier on every call it replays, so a beamer fixture's unit takes 4 to 34 times its seconds in the
# other modes (sound-a, run 41486298665: 20,082 unit-seconds against 2,748 planned; its one shard ran
# past the job's 90 minutes, #2145). Measured units come from sweeps-costs-verify.json; any other is
# its usual estimate times VERIFY_FACTOR (by the document's prefix, else the default).
COSTS_VERIFY = os.path.join(HERE, 'sweeps-costs-verify.json')
VERIFY_FACTOR = {'beamer': 15}
VERIFY_DEFAULT = 2


def verify_mode():
    return os.environ.get('FLASHTEX_SWEEP_BOXMEMO', '') == 'verify'


def verify_factor(doc):
    return next((f for p, f in VERIFY_FACTOR.items() if doc.startswith(p)), VERIFY_DEFAULT)


def load_costs():
    """Measured seconds per unit key; in verify mode the verify measurements, and every other key
    scaled by verify_factor (a key is `gate|tag|doc`)."""
    try:
        costs = json.load(open(COSTS))['seconds']
    except (OSError, ValueError, KeyError):
        costs = {}
    if verify_mode():
        try:
            measured = json.load(open(COSTS_VERIFY))['seconds']
        except (OSError, ValueError, KeyError):
            measured = {}
        costs = {k: v * verify_factor(k.split('|')[-1]) for k, v in costs.items()}
        costs.update(measured)
    return costs


def estimate(u, costs):
    if u['key'] in costs:
        return float(costs[u['key']])
    if verify_mode() and u['tool'] == 'soundness':
        return verify_factor(u['doc']) * _estimate(u)
    return _estimate(u)


def _estimate(u):
    if u['tool'] == 'span':
        return 30 + u['edits'] * SPAN_PER_EDIT.get(u['doc'], 20)
    if u['tool'] == 'readers':
        return 600
    if u['tool'] == 'xdoc':
        return u['estimate']
    t = PER_TRIAL.get(u['doc'], 3.5 if u['doc'].startswith('beamer') else 1) * u['trials'] * (2 if u['interleave'] else 1)
    return 5 + t


SOLO = ('readers',)  # timing-dependent (its thresholds were measured on a quiet machine): a shard of its own


def shards(tree, gates, target_s, j, costs=None):
    """The units of GATES packed into shards (longest first onto the least loaded shard), each about
    TARGET_S seconds of J parallel slots; a SOLO unit alone. Shards mix gates: a job's setup and its
    wait for a runner cost more than most gates' work. Deterministic: plan and run compute the same.
    Returns [(units, estimated unit-seconds)]."""
    costs = load_costs() if costs is None else costs
    every = [u for g in gates for u in units(tree, g)]
    us = sorted((u for u in every if u['tool'] not in SOLO), key=lambda u: (-estimate(u, costs), u['key']))
    out = []
    if us:
        total = sum(estimate(u, costs) for u in us)
        n = min(len(us), max(1, math.ceil(total / (target_s * j))))
        load = [0.0] * n
        packed = [[] for _ in range(n)]
        for u in us:
            k = min(range(n), key=lambda i: (load[i], i))
            packed[k].append(u)
            load[k] += estimate(u, costs)
        out = list(zip(packed, load))
    out += [([u], estimate(u, costs)) for u in every if u['tool'] in SOLO]
    return out


# --------------------------------------------------------------------------- run

def env():
    e = dict(os.environ, PYTHONHASHSEED='0', FLASHTEX_VERIFY_JUMP='1', FLASHTEX_VERIFY_OLDCACHE='1',
             FLASHTEX_VERIFY_PREPARED='1', FLASHTEX_VERIFY_RELOC='1')
    # BOX-MEMO (docs/design/engine-v2/BOX-MEMO.md), opt-in (Commander ruling on #1692):
    # FLASHTEX_SWEEP_BOXMEMO=on|verify|off runs the sweep's engines in that mode (sweeps.yml's
    # `boxmemo` input); unset, they run in the product's default. In verify mode each call the
    # guard admits is run normally and replayed, the whole engine state compared, and the run goes
    # on from the replay; a difference ends the host (exit 3), which the sweep reports. The
    # framed/TikZ fixtures (fixtures/real-world/framed-tikz-theorems, tikzcd-shaded-notes) and the
    # beamer ones make edits replay calls.
    # The from-scratch references of each soundness.py run, 3 at a time beside its host
    # (incr_bench.py's INCR_BENCH_REF_JOBS): the same comparisons; a unit left alone at the end of
    # its shard uses the idle cpus (#2145: beamer-polish in verify mode, 3656 s with one at a time).
    e.setdefault('INCR_BENCH_REF_JOBS', '3')
    bm = os.environ.get('FLASHTEX_SWEEP_BOXMEMO', '')
    if bm:
        e['FLASHTEX_BOXMEMO'] = bm
        if bm == 'verify':
            e['FLASHTEX_BOXMEMO_VERIFY_FAIL'] = '1'
    # FLASHTEX_SWEEP_BOXMEMO_SPANS=tikzpicture,tikzcd offers those environments as spans
    # (BOX-MEMO.md §18; sweeps.yml's `boxmemo_spans` input); unset, the product's default (none)
    spans = os.environ.get('FLASHTEX_SWEEP_BOXMEMO_SPANS', '')
    if spans:
        e['FLASHTEX_BOXMEMO_SPANS'] = spans
    return e


def last_json(text, pred=lambda r: True):
    for line in reversed(text.splitlines()):
        if line.startswith('{'):
            try:
                r = json.loads(line)
            except ValueError:
                continue
            if pred(r):
                return r
    return None


def prepare(tree, bench, gate):
    """The generated documents GATE reads (gates.sh's build step and the vol/lookup cases)."""
    ib = os.path.join(tree, 'tools/incr-bench')
    e = dict(env(), INCR_BENCH_DIR=bench)
    subprocess.run([sys.executable, f'{ib}/mkdocs.py'], env=e, check=True, stdout=subprocess.DEVNULL)
    if gate == 'sound-vol':
        subprocess.run([sys.executable, f'{ib}/genvol.py', bench], env=e, check=True, stdout=subprocess.DEVNULL)
    if gate == 'sound-lookup':
        subprocess.run([sys.executable, f'{ib}/genlookup.py', bench], env=e, check=True, stdout=subprocess.DEVNULL)


def run_unit(tree, bench, out, u, timeout):
    """One unit; for one that is not ok, the hosts' own stderr (why a host ended: src/host/crash.rs)
    is kept next to its output as raw/TAG.DOC.diag."""
    r = _run_unit(tree, bench, out, u, timeout)
    if r['status'] in ('ok', 'absent'):
        return r
    gate, tag, doc = u['key'].split('|')
    if u['tool'] == 'span':
        pats = [f"{bench}/dlspan/{doc}-{ENGINE}-{u['eol'] or 'lf'}-s{u['seed']}/*/h.{x}" for x in ('err', 'out')]
    elif u['tool'] == 'soundness':
        pats = [f"{bench}/sound-{tag}/{doc}.jsonl.host-stderr"]
    elif u['tool'] == 'xdoc':
        pats = [f"{out}/raw/{tag}.{doc}.jsonl.host-stderr"]
    else:
        pats = []
    with open(f"{out}/raw/{tag}.{doc}.diag", 'w') as f:
        for p in pats:
            for g in sorted(glob.glob(p)):
                tail = open(g, 'rb').read()[-20000:].decode('utf-8', 'replace')
                f.write(f'=== {g}\n{tail}\n')
    return r


def _run_unit(tree, bench, out, u, timeout):
    ib = os.path.join(tree, 'tools/incr-bench')
    gate, tag, doc = u['key'].split('|')
    stem = f"{out}/raw/{tag}.{doc}"
    os.makedirs(os.path.dirname(stem), exist_ok=True)
    r = dict(key=u['key'], tool=u['tool'], doc=doc)
    if u['tool'] == 'soundness':
        cmd = [sys.executable, f'{ib}/soundness.py', ENGINE, '-j', '1', '--trials', str(u['trials']), '--only', doc,
               '--dir', f'{bench}/sound-{tag}', '--out', f'{stem}.jsonl']
        if u['extra']:
            edit = f':{EDIT[doc]}' if doc in EDIT else ''
            cmd += ['--no-fixtures', '--extra', f'{bench}/src-{doc}:{doc}{edit}']
        if u['kinds']:
            cmd += ['--kinds', u['kinds']]
        if u['interleave']:
            cmd += ['--interleave']
        if u['host']:
            cmd += ['--host-args=' + u['host']]
        if u['toggle']:
            names = subprocess.run([sys.executable, f'{ib}/genlookup.py', '--names'], stdout=subprocess.PIPE,
                                   text=True, check=True).stdout.strip()
            cmd += ['--toggle-files', names]
        if u['allow_no_trials']:
            cmd += ['--allow-no-trials']
        if u.get('first_open'):
            cmd += ['--first-open']
    elif u['tool'] == 'xdoc':
        # (a tree from before xdoc.py: the harness's own, which drives the host's protocol only)
        # (and one from before --need-xdoc, which would ignore the per-document requirement: the
        # harness's too)
        x = f'{ib}/xdoc.py'
        if not os.path.exists(x) or u.get('need') and '--need-xdoc' not in open(x).read():
            x = os.path.join(HERE, 'xdoc.py')
        cmd = [sys.executable, x, ENGINE, '--docs', ','.join(u['docs']), '--rounds', str(u['rounds']),
               '--edits', str(u['edits']), '--fixtures', os.path.join(tree, 'fixtures'), '--out', f'{stem}.jsonl']
        if u.get('need'):
            cmd += ['--need-xdoc', ','.join(u['need'])]
    elif u['tool'] == 'span':
        cmd = [sys.executable, f'{ib}/dlspan.py', ENGINE, u['doc'], '--edits', str(u['edits']), '--seed', str(u['seed']),
               '--timeout', '7000']
        if u['frac'] is not None:
            cmd += ['--from', str(u['frac'])]
        if u['kinds']:
            cmd += ['--kinds', u['kinds']]
        if u['eol']:
            cmd += ['--eol', u['eol']]
    else:
        if not os.path.exists(f'{ib}/readers.py'):
            r.update(status='absent', seconds=0.0, exit=0)
            return r
        cmd = [sys.executable, f'{ib}/readers.py', f'{bench}/{ENGINE}', f'{out}/raw/readers']
    r['cmd'] = ' '.join(cmd)
    t0 = time.monotonic()
    run_env = dict(env(), INCR_BENCH_DIR=bench, **u.get('env', {}))
    try:
        p = subprocess.run(cmd, cwd=tree, env=run_env,
                           stdout=subprocess.PIPE,
                           stderr=subprocess.PIPE, text=True, errors='replace', timeout=timeout)
        code, so, se = p.returncode, p.stdout, p.stderr
    except subprocess.TimeoutExpired as e:
        so = e.stdout.decode('latin-1') if isinstance(e.stdout, bytes) else (e.stdout or '')
        code, se = 'timeout', f'timed out after {timeout} s'
    r['seconds'] = round(time.monotonic() - t0, 1)
    r['exit'] = code
    with open(f'{stem}.out', 'w') as f:
        f.write(so + ('\n--- stderr\n' + se if se else ''))
    if u['tool'] in ('soundness', 'xdoc'):
        tot = last_json(so, lambda x: 'compiles' in x and 'ok' in x)
        if tot is None:
            r.update(status='error', note=(se or so)[-600:])
            return r
        for k in ('compiles', 'ok', 'bad', 'conv', 'err', 'interrupted', 'skipped'):
            r[k] = tot.get(k, 0)
        if u['tool'] == 'xdoc':
            # BOX-MEMO's replays, and those of another document's entries (None: an engine from
            # before that count, which cannot pass this gate)
            r['hits'], r['xdoc_hits'] = tot.get('hits'), tot.get('xdoc_hits')
            # each document's, and the documents the gate names that replayed none
            r['xdoc_by_doc'] = tot.get('xdoc_by_doc')
            short = [n for n in u.get('need', []) if not (tot.get('xdoc_by_doc') or {}).get(n)]
        if tot['err'] or tot['bad'] or code != 0:
            r['status'] = 'bad' if tot['bad'] else 'error'
            r['note'] = '\n'.join(l for l in so.splitlines() if 'ERROR' in l or 'mismatches' in l
                                  or 'sound-xdoc:' in l)[-600:]
        elif tot['compiles'] == 0 and (u['tool'] == 'xdoc' or not tot['skipped']):
            # no such document in the tree, or no xdoc work was requested
            r.update(status='error', note=f'{u["tool"]} ran no document named {doc}')
        elif u['tool'] == 'xdoc' and run_env.get('FLASHTEX_BOXMEMO') == 'off':
            r.update(status='absent', note='not exercised (BOX-MEMO off)')
        elif u['tool'] == 'xdoc' and not tot.get('xdoc_hits'):
            r.update(status='error', note=('cross-document replay count not measured'
                                          if tot.get('xdoc_hits') is None else 'no cross-document replays'))
        elif u['tool'] == 'xdoc' and short:
            r.update(status='error', note=f"no cross-document replays in {', '.join(short)}")
        else:
            r['status'] = 'ok'
    elif u['tool'] == 'span':
        s = last_json(so, lambda x: x.get('summary'))
        if s is None:
            r.update(status='error', note=(se or so)[-600:])
            return r
        r['edits'], r['glyphs'] = s.get('edits', 0), s.get('glyphs', 0)
        r['wrong'] = s.get('line_bad', 0) + s.get('col_bad', 0) + s.get('glyph_count_bad', 0)
        r['status'] = 'ok' if code == 0 and not r['wrong'] else ('bad' if r['wrong'] else 'error')
        if r['status'] != 'ok':
            r['note'] = (se or so)[-600:]
    else:
        r['status'] = {0: 'ok', 1: 'bad'}.get(code, 'error')
        r['note'] = so[-1500:] if r['status'] != 'ok' else so[-400:]
    return r


def gate_list(text):
    gs = [g.strip() for g in text.split(',') if g.strip()]
    if not gs or gs == ['all']:
        return list(GATES)
    for g in gs:
        if g not in GATES:
            sys.exit(f'sweeps.py: no gate {g!r} (have: {", ".join(GATES)})')
    return [g for g in GATES if g in gs]  # gates.sh's order, each once


def cmd_run(a):
    k, n = map(int, a.shard.split('/'))
    gates = gate_list(a.gates)
    plan = shards(a.tree, gates, a.target * 60, a.j)
    if n != len(plan):
        sys.exit(f'sweeps.py: the plan has {len(plan)} shards, not {n} (a different tree or costs?)')
    us, est = plan[k]
    bench = os.environ.get('INCR_BENCH_DIR', '/tmp/incr-bench')
    os.makedirs(a.out, exist_ok=True)
    for g in sorted({u['key'].split('|')[0] for u in us}):
        prepare(a.tree, bench, g)
    t0 = time.monotonic()
    results = []
    with concurrent.futures.ThreadPoolExecutor(a.j) as ex:
        futs = {ex.submit(run_unit, a.tree, bench, a.out, u, a.timeout): u for u in us}
        for f in concurrent.futures.as_completed(futs):
            u = futs[f]
            try:
                r = f.result()
            except Exception as e:  # the harness itself
                r = dict(key=u['key'], tool=u['tool'], status='error', note=repr(e), seconds=0)
            results.append(r)
            print(f"{r['status']:6} {r.get('seconds', 0):7.0f}s {r['key']}"
                  + (f"  {r.get('compiles', '')} compiles, {r.get('bad', 0)} bad" if r['tool'] in ('soundness', 'xdoc') else '')
                  + (f", {r.get('xdoc_hits')} of {r.get('hits')} replays another document's"
                     if r['tool'] == 'xdoc' else '')
                  + (f"  {r.get('edits', '')} edits, {r.get('wrong', 0)} wrong" if r['tool'] == 'span' else ''),
                  flush=True)
            if r['status'] not in ('ok', 'absent') and r.get('note'):
                print('       ' + r['note'].replace('\n', '\n       '), flush=True)
    wall = time.monotonic() - t0
    ru = resource.getrusage(resource.RUSAGE_CHILDREN)
    cpus = os.cpu_count() or 1
    res = dict(side=a.side, sha=a.sha, shard=k, of=n, jobs=a.j, estimate=round(est),
               seconds=round(wall, 1), cpu_seconds=round(ru.ru_utime + ru.ru_stime), cpus=cpus,
               max_rss_mb=round(ru.ru_maxrss / 1024), units=sorted(results, key=lambda r: r['key']))
    json.dump(res, open(os.path.join(a.out, 'result.json'), 'w'), indent=1)
    bad = [r for r in results if r['status'] not in ('ok', 'absent')]
    print(f"shard {k + 1}/{n}: {len(results)} units in {wall:.0f}s (estimated {est / a.j:.0f}s), {len(bad)} not ok; "
          f"CPU {res['cpu_seconds']}s = {res['cpu_seconds'] / max(wall, 1) / cpus:.0%} of {cpus} cpus; "
          f"largest child {res['max_rss_mb']} MB")
    sys.exit(1 if bad else 0)


def cmd_plan(a):
    """The matrix on stdout: one entry per shard. With --detail F, F gets every shard's unit keys
    (what the summary checks the results against)."""
    gates = gate_list(a.gates)
    p = shards(a.tree, gates, a.target * 60, a.j)
    out = []
    for k, (us, est) in enumerate(p):
        gs = [g for g in GATES if any(u['key'].startswith(g + '|') for u in us)]
        label = ', '.join(g.replace('sound-', '') for g in gs)
        out.append(dict(side=a.side, sha=a.sha, gates=','.join(gates), shard=f'{k}/{len(p)}',
                        name=f'{a.side} {k + 1}/{len(p)}: {label}', id=f'{a.side}-{k}', units=len(us),
                        estimate_min=round(est / a.j / 60, 1)))
    if a.detail:
        json.dump(dict(side=a.side, sha=a.sha, gates=gates, shards=[[u['key'] for u in us] for us, _ in p]),
                  open(a.detail, 'w'))
    print(json.dumps(out))


# --------------------------------------------------------------------------- summary

def collect(dirs):
    rs = []
    for d in dirs:
        for f in sorted(glob.glob(os.path.join(d, '**', 'result.json'), recursive=True)):
            rs.append(json.load(open(f)))
    return rs


def cmd_summary(a):
    """Per side and gate: the units the plan expected (--plan: `plan --detail` files, a JSON list
    of them or one) against the units the results have."""
    rs = collect(a.dirs)
    plans = []
    for f in a.plan or []:
        p = json.load(open(f))
        plans += p if isinstance(p, list) else [p]
    gate_of = lambda key: key.split('|')[0]  # noqa: E731
    rows, failed, shard_rows = [], False, []
    sides = sorted({r['side'] for r in rs} | {p['side'] for p in plans}, key=lambda s: (s != 'ref', s))
    for side in sides:
        got = [r for r in rs if r['side'] == side]
        sp = [p for p in plans if p['side'] == side]
        want = {k for p in sp for s in p['shards'] for k in s}
        units_by_key = {u['key']: u for r in got for u in r['units']}
        gates = [g for g in GATES if g in {gate_of(k) for k in want | set(units_by_key)}]
        sha = (got or sp or [{}])[0].get('sha', '')
        planned = sum(len(p['shards']) for p in sp)
        shard_rows.append(f"{side} `{sha[:9]}`: {len(got)}/{planned or '?'} shards, slowest "
                          f"{max([r['seconds'] for r in got] or [0]) / 60:.1f} min, "
                          f"{sum(r['seconds'] for r in got) / 60:.0f} shard-minutes")
        for g in gates:
            us = [u for k, u in units_by_key.items() if gate_of(k) == g]
            missing = sorted(k for k in want if gate_of(k) == g and k not in units_by_key)
            bad_units = [u for u in us if u['status'] not in ('ok', 'absent')]
            row = dict(side=side, sha=sha, gate=g, units=len(us), expected=len([k for k in want if gate_of(k) == g]) or len(us),
                       compiles=sum(u.get('compiles', 0) for u in us), ok=sum(u.get('ok', 0) for u in us),
                       bad=sum(u.get('bad', 0) for u in us), wrong=sum(u.get('wrong', 0) for u in us),
                       edits=sum(u.get('edits', 0) for u in us), glyphs=sum(u.get('glyphs', 0) for u in us),
                       aborts=sum(1 for u in us if u['status'] == 'error'),
                       skipped=sum(u.get('skipped', 0) for u in us),
                       unit_minutes=round(sum(u.get('seconds', 0) for u in us) / 60, 1),
                       missing=missing[:20], n_missing=len(missing))
            absent = bool(us) and all(u['status'] == 'absent' for u in us)
            row['status'] = 'n/a' if absent and not missing else ('FAIL' if bad_units or missing or not us else 'pass')
            row['failures'] = [dict(key=u['key'], status=u['status'], note=u.get('note', '')[-300:]) for u in bad_units][:20]
            if side == 'ref' and row['status'] == 'FAIL':
                failed = True
            rows.append(row)
    md = ['| side | gate | status | units | compiles | ok | bad | wrong (span) | aborts | skipped | unit-minutes |',
          '|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|']
    for r in rows:
        wrong = f"{r['wrong']} of {r['glyphs'] / 1e6:.1f} M glyphs" if r['gate'] == 'span' else ''
        md.append(f"| {r['side']} `{r['sha'][:9]}` | {r['gate']} | **{r['status']}** | {r['units']}/{r['expected']} | "
                  f"{r['compiles']} | {r['ok']} | {r['bad']} | {wrong} | {r['aborts']} | {r['skipped']} | {r['unit_minutes']} |")
    md += [''] + [f'- {s}' for s in shard_rows]
    fails = [(r, f) for r in rows for f in r['failures']]
    if fails:
        md += ['', '**Not ok:**', '']
        for r, f in fails:
            md.append(f"- {r['side']} `{f['key']}`: {f['status']}" + (f" -- `{f['note'][-200:].strip().replace(chr(10), ' / ')}`" if f['note'] else ''))
    if any(r['n_missing'] for r in rows):
        md += ['', 'Missing units (a shard that did not report): ' + ', '.join(
            f"{r['side']} {r['gate']} ({r['n_missing']})" for r in rows if r['n_missing'])]
    text = '\n'.join(md) + '\n'
    print(text)
    if a.md:
        open(a.md, 'w').write(text)
    if a.json:
        json.dump(dict(failed=failed, rows=rows), open(a.json, 'w'), indent=1)
    sys.exit(1 if failed else 0)


def cmd_costs(a):
    """Measured seconds per unit, the larger where two results measured one (both sides count)."""
    measured = {}
    for r in collect(a.dirs):
        for u in r['units']:
            if u['status'] not in ('absent', 'error'):  # an error's seconds measure nothing
                measured[u['key']] = max(round(u.get('seconds', 0)), measured.get(u['key'], 0))
    out = dict(load_costs(), **measured) if a.merge else measured
    json.dump(dict(note='seconds per unit on a GitHub-hosted ubuntu-latest runner, %d units at a time '
                        '(sweeps.py costs)' % a.j, seconds=dict(sorted(out.items()))), sys.stdout, indent=0)
    print()


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest='cmd', required=True)
    sub.add_parser('gates')
    for name in ('plan', 'run'):
        p = sub.add_parser(name)
        p.add_argument('--tree', required=True)
        p.add_argument('--target', type=float, default=15, help='minutes per shard (default 15)')
        p.add_argument('-j', type=int, default=4, help='units at a time per shard (default 4)')
        p.add_argument('--side', default='ref')
        p.add_argument('--sha', default='')
        p.add_argument('--gates', default='all', help='comma-separated, or all (default)')
    sub.choices['plan'].add_argument('--detail', help="write every shard's unit keys here (summary --plan)")
    r = sub.choices['run']
    r.add_argument('--shard', required=True, help='K/N, 0 <= K < N, of the plan with the same arguments')
    r.add_argument('--out', required=True)
    r.add_argument('--timeout', type=int, default=6000, help='seconds per unit')
    s = sub.add_parser('summary')
    s.add_argument('dirs', nargs='+')
    s.add_argument('--plan', action='append', help='a plan --detail file (repeatable)')
    s.add_argument('--md')
    s.add_argument('--json')
    c = sub.add_parser('costs')
    c.add_argument('dirs', nargs='+')
    c.add_argument('-j', type=int, default=4)
    c.add_argument('--merge', action='store_true', help='keep the units sweeps-costs.json has and DIRs do not')
    a = ap.parse_args()
    if a.cmd == 'gates':
        print(' '.join(GATES))
    elif a.cmd == 'plan':
        cmd_plan(a)
    elif a.cmd == 'run':
        cmd_run(a)
    elif a.cmd == 'summary':
        cmd_summary(a)
    else:
        cmd_costs(a)


if __name__ == '__main__':
    main()
