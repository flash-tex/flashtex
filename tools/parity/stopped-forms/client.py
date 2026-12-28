"""Host client and comparison (from real-typing/rt.py)."""
import json, os, random, re, select, shutil, socket, struct, subprocess, sys, time, zlib
W = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, os.path.dirname(W))
from capture import split_accounting
ENV = dict(os.environ, SOURCE_DATE_EPOCH='1700000000', FORCE_SOURCE_DATE='1', FLASHTEX_PIN_CLOCK='1700000000.250000',
           FLASHTEX_FORMAT_CACHE_DIR=W + '/fmt', FLASHTEX_V3_CACHE=W + '/v3', FLASHTEX_POOL=os.environ['FLASHTEX_POOL'],
           PATH='/Library/TeX/texbin:' + os.environ['PATH'])
ACCEPT = ['diag-v1', 'span-shift-v1', 'shading', 'form-state', 'alpha', 'soft-mask', 'pattern', 'line-state', 'shading-pattern', 'image-state', 'progress-v1']
HELLO0, COMPILE, ATTEND = 1, 2, 9
HELLO, STARTED, FONT, IMAGE, PAGE, FORM, SOURCES, DIAGN, DONE, ERROR, PAGES, TOOL, SHIFT, PROGRESS = 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x52, 0x70
PRE = ['nice', '-n', '19']


class Crash(Exception): pass
class Hang(Exception): pass


class Host:
    def __init__(self, d, main, host, env={}, place='beside'):
        """`d`: the project folder, its output folder beside it (`d`-out), as the app has them."""
        self.shell = env.get('X_SHELL', os.environ.get('X_SHELL', 'default'))
        self.d, self.main, self.out = d, main, {'same': d, 'in': d + '/out'}.get(place, d + '-out'); os.makedirs(self.out, exist_ok=True)
        self.sock = f'/tmp/dr-{os.getpid()}-{os.path.basename(d)}.sock'
        if os.path.exists(self.sock): os.unlink(self.sock)
        self.log = open(d + '.host', 'wb')
        self.p = subprocess.Popen(PRE + [host, '--socket', self.sock, '--once', '--s0-cache', d + '.s0', '--profile', os.environ.get('PROFILE', 'balanced')][:None if not os.environ.get('NOS0') else 7 if os.environ['NOS0']=='1' else 3], env=dict(ENV, **env), stdin=subprocess.DEVNULL, stdout=self.log, stderr=self.log)
        t = time.time()
        while not os.path.exists(self.sock):
            time.sleep(.05)
            if self.p.poll() is not None or time.time() > t + 300: raise Crash('no socket')
        self.s = socket.socket(socket.AF_UNIX); self.s.connect(self.sock); self.buf = bytearray(); self.t0 = time.time()
        self.files, self.spans, self.fonts, self.images = {}, {}, {}, {}
        self.pages, self.forms, self.count, self.complete, self.current = {}, {}, 0, False, None
        self.id = self.started = self.settled = 0; self.done, self.sent, self.seen, self.ev, self.diag = {}, {}, {}, [], {}; self.last = time.time(); self.errors = []
        self.send(HELLO0, dict(protocol='display-list-v3', version=[3, 3], client='wrong-pages', accept=ACCEPT))
        k, b = self.frame(); assert k == HELLO, b[:200]

    def send(self, k, j):
        b = json.dumps(j).encode()
        try: self.s.sendall(struct.pack('<IB', len(b) + 1, k) + b)
        except OSError as e: raise Crash(f'send: {e}')

    def read(self, n):
        while len(self.buf) < n:
            x = self.s.recv(1 << 20)
            if not x: raise Crash('the host closed the connection')
            self.buf += x
        x = bytes(self.buf[:n]); del self.buf[:n]; return x

    def waiting(self, s): return bool(self.buf) or bool(select.select([self.s], [], [], max(0, s))[0])
    def frame(self): n, k = struct.unpack('<IB', self.read(5)); return k, self.read(n - 1)

    def compile(self, view, edits=()):
        self.id += 1; self.sent[self.id] = time.time()
        self.send(COMPILE, dict(id=self.id, root=self.d, main=self.main, format='xelatex' if os.environ.get('XE') else 'pdflatex', shell_escape=self.shell, output_dir=self.out, jobname=os.path.basename(self.main).replace('.tex', ''),
                                incremental=True, external_tools='auto', font_formats=['type3', 'truetype', 'opentype'], halt_on_error=False, edits=list(edits), **(dict(viewport=view) if view else {})))

    def attend(self, view, path, offset): self.send(ATTEND, dict(viewport=view, path=path, offset=offset))

    def event(self):
        k, b = self.frame(); self.last = now = time.time(); t = round(now - self.t0, 3)
        if k == FONT: i, = struct.unpack_from('<I', b); self.fonts[i] = b[4:36].hex()
        elif k == IMAGE: j = json.loads(b); self.images[j['id']] = (os.path.basename(j['file']), j.get('page'), j.get('width'), j.get('height'), j.get('page_box'))
        elif k == SOURCES:
            j = json.loads(b); self.files.update(dict(j.get('files', []))); self.spans.update((x[0], (x[1], x[2])) for x in j.get('spans', []))
            if os.environ.get('DUMPS'): self.ev.append((t, 'SPANS', [(x[0], x[2]) for x in j.get('spans', []) if self.files.get(x[1], '').endswith(os.environ['DUMPS'])][:6]))
        elif k == SHIFT:
            for f, a, by in json.loads(b)['shifts']:
                for s, (g, l) in list(self.spans.items()):
                    if g == f and l >= a: self.spans[s] = (g, l + by)
        elif k in (PAGE, FORM):
            i, = struct.unpack_from('<I', b)
            if k == FORM: self.forms[i] = (b, dict(self.fonts), dict(self.images)); return
            self.pages[i] = (b, self.fonts.copy(), self.images.copy()); self.ev.append((t, 'page', i)); os.environ.get('DUMPS') and i == 0 and self.ev.append((t, 'p1 spans', sorted({struct.unpack('<I', a)[0] for q, c in sections(b) if q == 3 for k_, a in ops(c) if k_ == 0xC})[:16]))
            for c in range(self.started, 0, -1):  # (this page answers every key up to the compile that drew it)
                if c in self.seen: break
                self.seen[c] = now
        elif k in (STARTED, DONE, ERROR, PAGES, TOOL):
            j = json.loads(b)
            self.ev.append((t, {STARTED: 'STARTED', DONE: 'DONE', ERROR: 'ERROR', PAGES: 'PAGES', TOOL: 'TOOL'}[k], {x: j[x] for x in ('id', 'mode', 'status', 'stages', 'event', 'tool', 'provisional', 'complete', 'count', 'current', 'stale', 'ran', 'rounds', 'limit', 'keep', 'cause', 'restart_page', 'converged_at', 'typeset_pages', 'elapsed_ms', 'cold_reason', 'exit_code', 'pages', 'message', 'passes') if x in j}))
            if k == STARTED:
                self.started = j['id']
                if not j.get('keep'): self.pages, self.fonts, self.images, self.forms, self.spans, self.files = {}, {}, {}, {}, {}, {}
            if k == PAGES: self.count, self.complete, self.current = j['count'], j['complete'], j
            if k == DONE:
                self.done[j['id']] = j
                if j['status'] != 'cancelled':
                    for c in range(j['id'], 0, -1):
                        if c in self.seen: break
                        self.seen[c] = now
            if k == TOOL and j.get('event') == 'settled': self.settled = j['id']
            if k == ERROR: self.errors.append(j)

    def run(self, until):
        """Take what comes until the clock says `until`."""
        while (w := until - time.time()) > 0:
            if self.waiting(w): self.event()

    def settle(self, limit, quiet=1.5):
        t = time.time(); idle = 0  # (counted in waits: a paused process is not a hung one)
        while not (self.id in self.done and self.done[self.id]['status'] != 'cancelled' and self.settled == self.id):
            if self.waiting(2): self.event(); idle = 0; continue
            idle += 2
            if self.p.poll() is not None: raise Crash(f'exit {self.p.returncode}')
            bad = [d for i, d in self.done.items() if d.get('status') == 'failed' and i > 1]
            if bad: raise Crash('a compile failed: ' + str(bad[0].get('message')))
            if idle > limit: raise Hang(f'nothing for {limit:.0f} s, {time.time() - t:.0f} s after the last key; done {sorted(self.done)[-1:]}, settled {self.settled}, sent {self.id}')
        took = time.time() - t
        while time.time() - self.last < quiet:
            if self.waiting(.2): self.event()
        while not self.complete and time.time() - self.last < 20:
            if self.waiting(.5): self.event()
        return took

    def result(self):
        o = {'complete': self.complete, 'done': (self.done[self.id]['status'], self.done[self.id].get('pages')), 'count': self.count,
             'pages': [canon(self, self.pages.get(i)) for i in range(self.count)], 'places': [places(self, self.pages.get(i)) for i in range(self.count)], 'files': {}}
        if o['complete'] and o['done'][0] == 'ok' and os.environ.get('COUNT', '1') == '1':  # (the pages told against the PDF's)
            i = subprocess.run(['pdfinfo', f"{self.out}/{os.path.basename(self.main).replace('.tex', '')}.pdf"], capture_output=True, text=True).stdout
            n = re.search(r'Pages:\s+(\d+)', i)
            if n and int(n[1]) != self.count: raise Crash(f'told {self.count} pages, the PDF has {n[1]}')
        for r, _, ns in os.walk(self.out):
            for n in ns:
                p = os.path.join(r, n); e = n.rsplit('.', 1)[-1]
                if e in ('fls', 'gz') or n.startswith('.'): continue
                b = open(p, 'rb').read()
                b = re.sub(b'\n?'.join(re.escape(self.d[i]).encode() for i in range(len(self.d))), b'ROOT', b)
                if e == 'pdf': b = re.sub(rb'/ID \[<[0-9A-F]+> <[0-9A-F]+>\]', b'/ID', b)
                if e == 'log': b = split_accounting(b.decode('latin-1'))[0]; b = b.encode('latin-1') if isinstance(b, str) else b
                o['files'][os.path.relpath(p, self.out)] = b
        return o

    def end(self):
        try: self.s.close()
        except OSError: pass
        try: self.p.wait(5)
        except subprocess.TimeoutExpired: self.p.kill(); self.p.wait()
        if os.path.exists(self.sock): os.unlink(self.sock)


SIZE = {2: 17, 3: 4, 4: 4, 7: 0, 8: 0, 0xB: 4, 0xD: 1, 0xE: 4, 0x11: 8, 0x12: 8}


def ops(c):
    p = 0; u = lambda q: struct.unpack_from('<I', c, q)[0]
    while p < len(c):
        o = c[p]
        if o == 1: n = 14
        elif o in SIZE: n = SIZE[o]
        elif o in (5, 6, 0x15): n = 8
        elif o == 0xC: n = 4
        elif o in (9, 0xA): n = 1 + 8 * c[p + 1]
        elif o in (0xF, 0x10): n = 5 + 8 * c[p + 5]
        elif o in (0x13, 0x17): n = 28 + 8 * struct.unpack_from('<H', c, p + 1 + 18)[0]
        elif o == 0x14: n = 8 + u(p + 5)
        elif o == 0x16: a = u(p + 1); b = u(p + 5 + a); n = 8 + a + b + 1 + 8 * c[p + 9 + a + b]
        else: raise ValueError(f'opcode {o}')
        yield o, c[p + 1:p + 1 + n]; p += 1 + n


def sections(b, at=120):
    n, = struct.unpack_from('<I', b, at); at += 4
    for _ in range(n):
        t, l = struct.unpack_from('<II', b, at); yield t, b[at + 8:at + 8 + l]; at += 8 + l


def canon(h, page, deep=0):
    """What a page draws, without resource numbers: they differ between sessions."""
    if not page: return None
    b, fonts, images = page; o = [b[8:88].hex()]
    for t, c in sections(b):
        if t == 3:
            x = []; crc = 0
            for k, a in ops(c):
                if k == 0xC: continue
                if k == 1: a = fonts.get(struct.unpack_from('<H', a)[0], '?').encode() + a[2:12]
                elif k == 5: a = repr(images.get(struct.unpack_from('<I', a)[0])).encode() + a[4:]
                elif k in (6, 0x15): f = h.forms.get(struct.unpack_from('<I', a)[0]); a = repr(canon(h, f, deep + 1) if f and deep < 5 else None).encode() + a[4:]
                crc = zlib.crc32(bytes([k]) + a, crc)
            o.append((3, crc))
        elif t in (1, 2, 6, 8, 9, 10): o.append((t, zlib.crc32(c)))
        elif t in (4, 5): o.append((t, [x[1:] if t == 4 else x for x in (links(c) if t == 4 else [c.hex()])]))
    return repr(o)


def links(c):
    p, o = 4, []
    for _ in range(struct.unpack_from('<I', c)[0]):
        r = c[p:p + 16].hex(); s, k, f = struct.unpack_from('<IBI', c, p + 16); p += 25; q = c[p:p + f]; p += f
        m, = struct.unpack_from('<I', c, p); o.append((s, r, k, q.hex(), c[p + 4:p + 4 + m].hex())); p += 4 + m
    return o


def places(h, page):
    """The source line of every glyph run of a page (what a click on it goes to)."""
    if not page: return None
    o = []
    for t, c in sections(page[0]):
        if t == 3:
            for k, a in ops(c):
                if k == 0xC:
                    s, = struct.unpack('<I', a); f, l = h.spans.get(s, (None, 0)) if s else (None, 0); f = h.files.get(f, '?').replace(h.d, 'ROOT') if f else None
                    if not o or o[-1] != (f, l): o.append((f, l))
                elif k == 1: o.append(struct.unpack('<H', a[12:14])[0])  # (its column)
        elif t == 4:
            for x in links(c): f, l = h.spans.get(x[0], (None, 0)) if x[0] else (None, 0); o.append(('link', h.files.get(f, '?').replace(h.d, 'ROOT') if f else None, l))
    return o




def pdf(b):
    """The objects of a PDF, streams unpacked, without the times pictures were converted at (epstopdf)."""
    import zlib
    if b is None: return None
    o = {}
    for m in re.finditer(rb'(?:^|\n)(\d+) 0 obj\s(.*?)\nendobj', b, re.S):
        d = m[2]; k = d.find(b'stream\n')
        if k >= 0 and b'FlateDecode' in d[:k]:
            try: d = d[:k] + zlib.decompressobj().decompress(d[k + 7:])
            except zlib.error: pass
        o[int(m[1])] = re.sub(rb"/(?:CreationDate|ModDate) \(D:[^)]*\)", b'', d)
    return len(b), o


def compare(label, a, b):
    n = max(a['count'], b['count']); g = lambda x, k, i: x[k][i] if i < len(x[k]) else None
    c = dict(label=label, pages=(a['count'], b['count']), complete=(a['complete'], b['complete']), done=(a['done'], b['done']))
    c['wrong pages'] = [i + 1 for i in range(n) if g(a, 'pages', i) != g(b, 'pages', i)]
    c['wrong places'] = [i + 1 for i in range(n) if g(a, 'places', i) != g(b, 'places', i)]
    c['files'] = sorted(f for f in set(a['files']) | set(b['files']) if not f.endswith('missfont.log') and f in b['files'] and a['files'].get(f) != b['files'].get(f) and not (f.endswith('.pdf') and pdf(a['files'].get(f)) == pdf(b['files'].get(f))))
    c['same'] = not c['wrong pages'] and not [f for f in c['files'] if not f.endswith(('.log', '.blg', '.ilg', '.glg'))] and a['count'] == b['count'] and a['complete'] and a['done'] == b['done']
    return c


