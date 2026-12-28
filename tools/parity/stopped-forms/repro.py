"""A stopped run's drawing takes the place of an old one (preview only).
FLASHTEX_POOL=<repo>/crates/flashtex-engine/pdftex.pool python3 tools/parity/stopped-forms/repro.py <flashtex-host>
Opens doc.tex, inserts typed.txt on page 3, takes it out 8 ms later (the text is as before), and compares
every page the host has sent with what it sent when the document was opened. Exit 1: a page differs."""
import os, shutil, sys, time
import client
d = client.W + '/run/doc'; shutil.rmtree(client.W + '/run', ignore_errors=True); os.makedirs(d)
t = open(client.W + '/doc.tex', 'rb').read(); x = open(client.W + '/typed.txt').read(); open(d + '/main.tex', 'wb').write(t)
at = t.index(b'W2n1 ') + 5; gap = float(os.environ.get('GAP', '8')) / 1000
h = client.Host(d, 'main.tex', os.path.abspath(sys.argv[1])); h.compile(0); h.settle(200, .6); a = h.result()
h.compile(2, [dict(path='main.tex', offset=at, delete=0, insert=x)]); time.sleep(gap)
h.compile(2, [dict(path='main.tex', offset=at, delete=len(x.encode()), insert='')]); h.settle(200, .6); b = h.result(); h.end()
bad = [i + 1 for i in range(max(a['count'], b['count'])) if a['pages'][i:i + 1] != b['pages'][i:i + 1]]
print('pages', a['count'], b['count'], 'all current:', b['complete'], 'wrong pages:', bad); sys.exit(bool(bad))
