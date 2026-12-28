"""Every piece of engine state outside the word space is classified (restart audit, 2026-12-27).

An edit restarts the engines at a saved page and joins the old run where the
states are equal. The ported program's own globals cannot be missed: web2rust
generates the save, the put-back and the comparison from the full list
(`visit_scalars`, `visit_files`, the arena arrays), and the C-part structs
are listed field by field by `codec_struct!`, whose decoder does not compile
with a field left out. A Rust `static` or `thread_local!` has no such
guard: one added to hold something a run reads later is neither saved at a
restart point nor compared at a join, and nothing fails.

So each one in the two engine crates is listed in engine_statics.txt with
what it is:

  saved     recorded at a restart point and put back (ExtRecord, CState)
  journal   a log of the run, cut back to its length at the restart point
  command   set and read within one command; no restart point falls inside
  cache     answers checked against the state or keyed by content
  config    fixed before the run's first restart point (switches, the clock)
  session   bookkeeping of the incremental machinery or a measurement; the
            TeX program never reads it
  unreviewed  listed on 2026-12-27 and not yet read by the audit

A static that is added, renamed or removed fails this test until the list
says what it is. Before choosing a class other than `saved` or `journal`
for one a run reads, check that a restart from a saved page and a join
cannot see a value a run from scratch would not have.

Also: every field of `ExtRecord` (the pdfTeX engine's record of that
state) is put back by `restore_ext`, or is named below with the reason.
"""

import re
import unittest
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
LIST = Path(__file__).with_name("engine_statics.txt")
CRATES = ("crates/flashtex-engine/src", "crates/flashtex-xetex/src")
CLASSES = {"saved", "journal", "command", "cache", "config", "session", "unreviewed"}
# (`&'static crate::T` in a signature is a lifetime, not a static)
STATIC = re.compile(r"^[^\n/]*\bstatic (?:mut )?(\w+)\s*:(?!:)", re.M)

# ExtRecord fields `restore_ext` does not put back itself.
NOT_PUT_BACK = {
    "reads": "the read journal's lengths: the session cuts its own copy (incr)",
    "dorm": "READ-TRACK's counts: a restore starts another epoch (dorm_new_epoch)",
}


def scan():
    found = Counter()
    for crate in CRATES:
        for path in sorted((ROOT / crate).rglob("*.rs")):
            rel = path.relative_to(ROOT).as_posix()
            if "/generated/" in rel or rel.endswith("tests.rs"):
                continue
            text = path.read_text(encoding="utf-8")
            for m in STATIC.finditer(text):
                # (an `extern` static has no initializer: another library's constant)
                rest = text[m.end() : m.end() + 400]
                eq, end = rest.find("="), rest.find(";\n")
                if eq >= 0 and (end < 0 or eq < end):
                    found[(rel, m.group(1))] += 1
    return found


def listed():
    out = {}
    for n, line in enumerate(LIST.read_text(encoding="utf-8").splitlines(), 1):
        if not line.strip() or line.startswith("#"):
            continue
        parts = line.split()
        assert len(parts) == 4, f"engine_statics.txt:{n}: want `path NAME count class`"
        out[(parts[0], parts[1])] = (int(parts[2]), parts[3])
    return out


class EngineStatics(unittest.TestCase):
    def test_every_static_is_classified(self):
        found, known = scan(), listed()
        self.assertGreater(len(found), 200, "the scan found too few statics: has the source moved?")
        new = sorted(f"{p} {n} {c}" for (p, n), c in found.items() if known.get((p, n), (0,))[0] != c)
        gone = sorted(f"{p} {n}" for (p, n) in known if (p, n) not in found)
        self.assertFalse(
            new,
            "statics not in tools/ci-guards/engine_statics.txt (path NAME count): say what each is "
            "(see this file's header), and save or compare it if a run can read it later",
        )
        self.assertFalse(gone, "engine_statics.txt lists statics that are gone: remove the lines")

    def test_classes_are_known(self):
        for (p, n), (_, c) in listed().items():
            self.assertIn(c, CLASSES, f"{p} {n}")

    def test_restore_puts_back_every_recorded_field(self):
        src = (ROOT / "crates/flashtex-engine/src/checkpoint.rs").read_text(encoding="utf-8")
        body = src[src.index("pub struct ExtRecord {") :]
        fields = re.findall(r"^    pub (\w+):", body[: body.index("\n}\n")], re.M)
        self.assertGreater(len(fields), 15)
        put = src[src.index("pub fn restore_ext(") :]
        put = put[: put.index("\n    }\n")]
        for f in fields:
            if f in NOT_PUT_BACK:
                self.assertNotIn(f"rec.{f}", put, f"{f} is put back now: take it out of NOT_PUT_BACK")
            else:
                self.assertRegex(put, rf"rec\.{f}\b", f"ExtRecord.{f} is recorded and never put back")


if __name__ == "__main__":
    unittest.main()
