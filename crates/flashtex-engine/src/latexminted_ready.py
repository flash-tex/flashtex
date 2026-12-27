# One `latexminted` process that has done its start: `latexminted.rs`.
# Its argument is the launcher; descriptor 0 is the engine's socket.
# A request is a command line's words, a reply the exit code (-1: a signal).
import sys

prog = sys.argv[1]
# (as the interpreter sets it for `python3 prog`; not the working directory)
if not getattr(sys.flags, "safe_path", False):
    del sys.path[0]
    import os

    sys.path.insert(0, os.path.dirname(os.path.realpath(prog)))
import os
import runpy

engine = os.dup(0)
null = os.open(os.devnull, os.O_RDWR)
os.dup2(null, 0)


def run(args):
    sys.argv = [prog] + args
    runpy.run_path(prog, run_name="__main__")


# The launcher finds its wheels; then what every command imports, and the
# settings that takes from kpsewhich and `.latexminted_config`.
terminal = os.dup(1)
os.dup2(null, 1)
try:
    run(["--version"])
except SystemExit:
    pass
import latexminted.command_batch
import latexminted.command_clean
import latexminted.command_highlight
import latexminted.command_styledef

sys.stdout.flush()
os.dup2(terminal, 1)
os.close(terminal)
os.close(null)

while True:
    request = b""
    while not request.endswith(b"\n"):
        more = os.read(engine, 4096)
        if not more:
            sys.exit()
        request += more
    child = os.fork()
    if not child:
        os.close(engine)
        run(request.decode("ascii").split())
        sys.exit()
    status = os.waitpid(child, 0)[1]
    code = os.WEXITSTATUS(status) if os.WIFEXITED(status) else -1
    os.write(engine, b"%d\n" % code)
