# Which tlnet packages the fixtures need beyond the pinned image, and their
# SHA-256, each archive checked against the signed texlive.tlpdb.
import hashlib, os, re, subprocess, sys, urllib.request
repo, tlpdb = sys.argv[1], open(sys.argv[2], encoding='utf-8').read()
tl = subprocess.check_output(['kpsewhich', '-var-value', 'SELFAUTOPARENT'], text=True).strip()
pk = {}
for b in tlpdb.split('\n\n'):
    m = re.match(r'name (\S+)', b)
    if m: pk[m[1]] = b
owner = {}
for n, b in pk.items():
    for f in re.findall(r'^ RELOC/(\S+)', b, re.M):
        owner.setdefault(os.path.basename(f), n)
pins = {}
def add(n):
    if n in pins: return False
    u = f'{repo}/archive/{n}.tar.xz'
    d = urllib.request.urlopen(u, timeout=120).read()
    want = re.search(r'^containerchecksum (\S+)', pk[n], re.M)[1]
    assert hashlib.sha512(d).hexdigest() == want, n
    rev = re.search(r'^revision (\S+)', pk[n], re.M)[1]
    pins[n] = (hashlib.sha256(d).hexdigest(), rev)
    open('/tmp/a.tar.xz', 'wb').write(d)
    subprocess.check_call(['tar', '-xJf', '/tmp/a.tar.xz', '-C', tl + '/texmf-dist'])
    subprocess.check_call(['mktexlsr', tl + '/texmf-dist'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    print('added', n, rev, flush=True)
    return True
have = lambda f: subprocess.run(['kpsewhich', f], stdout=subprocess.DEVNULL).returncode == 0
for seed in sys.argv[3].split():
    n, f = seed.split('=')
    print(seed, 'in the image' if have(f) else 'missing')
    if not have(f): add(n)
for d in sys.argv[4:]:
    for _ in range(40):
        r = subprocess.run(['pdflatex', '-interaction=nonstopmode', '-halt-on-error', '-shell-escape', 'main.tex'], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        out = r.stdout.decode('latin-1').replace('\n', '')
        m = re.search(r"File `([^']+)' not found|Font [^=]*=(\S+) .*?not loadable|I can't find file `([^']+)'", out)
        if r.returncode == 0 or not m: break
        f = next(x for x in m.groups() if x)
        c = [f, f + '.sty', f + '.tfm', f + '.tex']
        o = next((owner[x] for x in c if x in owner), None)
        if not o or not add(o): print(d, 'stuck on', f, o); break
    print(d, 'exit', r.returncode, '' if r.returncode == 0 else r.stdout.decode('latin-1')[-600:])
print('PINS')
for n, (h, rev) in sorted(pins.items()): print(n, h, 'r' + rev)
