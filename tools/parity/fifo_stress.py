"""Throwaway: N writers at once through a FIFO (as pt1stream.LogPipe) or an anonymous pipe named /dev/fd/K."""
import hashlib, os, subprocess, sys, threading, time
exe, work, mb, jobs = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
os.makedirs(work, exist_ok=True)
lock = threading.Lock()

def expected(total):
    h, n, left = hashlib.sha256(), 0, total
    while left:
        b = "".join("%015d abcdefghijklmnopqrstuvwxyz\n" % i for i in range(n, n + 20000)).encode(); n += 20000
        b = b[:left]; h.update(b); left -= len(b)
    return h.hexdigest()

def one(i, route, want):
    if route == "fifo":
        path = os.path.join(work, f"f{i}"); os.path.lexists(path) and os.remove(path); os.mkfifo(path)
        r = os.open(path, os.O_RDONLY | os.O_NONBLOCK); w = os.open(path, os.O_WRONLY | os.O_NONBLOCK); os.set_blocking(r, True); fds = ()
    else:
        r, w = os.pipe(); path = f"/dev/fd/{w}"; fds = (w,)
    p = subprocess.Popen([exe, path, str(mb)], stderr=subprocess.PIPE, pass_fds=fds)
    if route != "fifo":
        os.close(w)
    got = [0, hashlib.sha256()]
    def rd():
        with os.fdopen(r, "rb", buffering=0) as f:
            while True:
                b = f.read(1 << 20)
                if not b: break
                got[0] += len(b); got[1].update(b)
                if got[0] % 7 == 0: time.sleep(0.0005)
    t = threading.Thread(target=rd); t.start()
    err = p.stderr.read().decode(); p.wait()
    if route == "fifo": os.close(w)
    t.join()
    with lock:
        print(f"{route} writer {i}: read {got[0]} {'intact' if got[1].hexdigest() == want else 'CORRUPT'} exit {p.returncode}\n  " + err.strip().replace("\n", "\n  "), flush=True)

want = expected(mb << 20)
for rnd in range(3):
    for route in ("fifo", "pipe"):
        t0 = time.time(); ts = [threading.Thread(target=one, args=(i, route, want)) for i in range(jobs)]
        [t.start() for t in ts]; [t.join() for t in ts]; print(f"round {rnd} {route}: {time.time()-t0:.0f} s", flush=True)
