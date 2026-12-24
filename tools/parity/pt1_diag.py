#!/usr/bin/env python3
"""Throwaway diagnosis (never to land): which engine's traced log, read through
which route (a named pipe or a plain file), changes between runs of one document.

    pt1_diag.py --oracle PDFTEX --engine INITEX --engine-env K=V... --work DIR [--runs N] [-j N] DOC...
"""
import argparse, concurrent.futures as cf, difflib, itertools, os, shutil, sys, time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import capture, parity, pt1stream, tiers  # noqa: E402


class Tee(pt1stream.LogPipe):
    """A LogPipe that also keeps what it read, on disk."""
    def __init__(self, path, workdir, dump):
        super().__init__(path, workdir, None)
        self.dump, self.reads, self.n = open(dump, "wb"), 0, 0

    def _take(self, b):
        self.dump.write(b)
        self.reads += 1
        self.n += len(b)
        super()._take(b)

    def __exit__(self, *exc):
        r = super().__exit__(*exc)
        self.dump.close()
        return r


def first_diff(a, b):
    """Offset of the first differing byte of two files, or None."""
    off = 0
    with open(a, "rb") as f, open(b, "rb") as g:
        while True:
            x, y = f.read(1 << 22), g.read(1 << 22)
            if x != y:
                n = min(len(x), len(y))
                lo, hi = 0, n
                while lo < hi:
                    m = (lo + hi) // 2
                    if x[lo:m + 1] == y[lo:m + 1]:
                        lo = m + 1
                    else:
                        hi = m
                return off + lo
            if not x:
                return None
            off += len(x)


def lines_at(path, off, back=300, fwd=6000):
    with open(path, "rb") as f:
        f.seek(max(0, off - back))
        return f.read(back + fwd).decode("latin-1").split("\n")[1:40]


def one(doc, name, exe, env, a):
    out = []
    work = os.path.join(a.work, doc["id"].replace("/", "_"), name)
    os.makedirs(os.path.dirname(work), exist_ok=True)
    meta, _, pdf = tiers.run_tex(doc, exe, work, trace=False, extra_env=env)
    if not meta["ok"]:
        return [f"{doc['id']} {name}: not converged: {meta.get('why')}"]
    stem = os.path.splitext(os.path.basename(doc["entry"]))[0]
    logp = os.path.join(work, stem + ".log")
    args = capture.interaction_args() + [f"-jobname={stem}", capture.first_line(doc["entry"], trace=True)]
    ref, cur = work + ".ref", work + ".cur"
    for i in range(a.runs):
        route = "file" if i % 3 == 0 else "pipe"
        t = time.time()
        note = ""
        if route == "file":
            if os.path.lexists(logp):
                os.remove(logp)
            code, to = capture.run_engine(exe, tiers.FMT, args, work, env)
            shutil.move(logp, cur)
        else:
            with Tee(logp, work, cur) as p:
                code, to = capture.run_engine(exe, tiers.FMT, args, work, env)
            note = f" reads={p.reads} read={p.n}"
            if p.replaced:
                note += " REPLACED"
        size = os.path.getsize(cur)
        fp = pt1stream.fingerprint_file(cur, work)
        line = f"{doc['id']} {name} run {i} {route}: exit {code} {size} bytes {time.time()-t:.1f}s strict {fp['strict']['sha256'][:12]}{note}"
        if i == 0:
            os.replace(cur, ref)
            out.append(line)
            continue
        d = first_diff(ref, cur)
        out.append(line + (" same" if d is None else f" DIFFERS from run 0 at byte {d} (size {size - os.path.getsize(ref):+d})"))
        if d is not None:
            x, y = lines_at(ref, d), lines_at(cur, d)
            out += ["      " + ln[:240] for ln in itertools.islice(difflib.unified_diff(x, y, "run 0", f"run {i}", lineterm="", n=2), 40)]
    os.replace(ref, work + ".keep")
    return out


def job(t):
    doc, sides, a = t
    out, fps = [], {}
    for name, exe, env in sides:
        out += one(doc, name, exe, env, a)
    d = os.path.join(a.work, doc["id"].replace("/", "_"))
    keep = [os.path.join(d, n + ".keep") for n, _, _ in sides]
    if all(map(os.path.exists, keep)):
        txt = []
        fp = [pt1stream.fingerprint_file(k, os.path.join(d, n)) for k, (n, _, _) in zip(keep, sides)]
        r = tiers.compare_pt1_streamed(*fp)
        out.append(f"{doc['id']} oracle against engine (run 0, plain files): P-T1 {'pass' if r['ok'] else 'FAIL ' + str(r.get('log_lines'))}")
    shutil.rmtree(d, ignore_errors=True)
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--oracle", required=True)
    ap.add_argument("--engine", required=True)
    ap.add_argument("--engine-env", action="append", default=[])
    ap.add_argument("--work", required=True)
    ap.add_argument("--runs", type=int, default=6)
    ap.add_argument("-j", type=int, default=3)
    ap.add_argument("docs", nargs="+")
    a = ap.parse_args()
    docs = []
    for n in a.docs:
        d = os.path.join(HERE, "..", "..", "fixtures", "real-world", n)
        tex = [f for f in os.listdir(d) if f.endswith(".tex")]
        docs.append({"id": n, "dir": d, "entry": "main.tex" if "main.tex" in tex else tex[0]})
    env = dict(e.split("=", 1) for e in a.engine_env)
    sides = [("oracle", a.oracle, None), ("engine", a.engine, env)]
    with cf.ProcessPoolExecutor(a.j) as ex:
        for f in cf.as_completed([ex.submit(job, (d, sides, a)) for d in docs]):
            print("\n".join(f.result()), flush=True)


if __name__ == "__main__":
    main()
