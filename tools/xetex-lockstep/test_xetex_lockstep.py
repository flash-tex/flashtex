"""Tests for the XeTeX lockstep harness's pure logic (no TeX, no engine).

    python3 -m unittest discover -s tools/xetex-lockstep -p 'test_*.py' -v
"""

import json
import os
import struct
import sys
import tempfile
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

import fontmatch  # noqa: E402
import latex  # noqa: E402
import run  # noqa: E402


def pre(comment=b"abc"):
    return bytes([247, 7]) + bytes(12) + bytes([len(comment)]) + comment


POST = bytes([249]) + bytes(5) + bytes([223] * 4)


def natrec(path, flags=0):
    rec = (bytes([252]) + (1).to_bytes(4, "big") + (655360).to_bytes(4, "big")
           + flags.to_bytes(2, "big") + bytes([len(path)]) + path
           + (0).to_bytes(4, "big"))
    for bit in (0x0200, 0x1000, 0x2000, 0x4000):
        if flags & bit:
            rec += bit.to_bytes(4, "big")
    return rec


def paged(path):
    """Two pages after a native font record; the second bop points at the first."""
    head = pre() + natrec(path)
    bop = lambda prev: bytes([139]) + bytes(40) + prev.to_bytes(4, "big", signed=True)
    return head + bop(-1) + bytes([140]) + bop(len(head)) + bytes([140]) + POST


def w(path, text="x"):
    with open(path, "w") as fh:
        fh.write(text)


def r(path):
    with open(path) as fh:
        return fh.read()


class NormaliseXdv(unittest.TestCase):

    def test_non_xdv_returned_unchanged(self):
        for data in (b"", b"short", b"\0" * 20, bytes([246]) + bytes(20)):
            self.assertEqual(run.normalise_xdv(data), data)

    def test_unwalkable_stream_keeps_rest(self):
        data = pre() + bytes([255, 1, 2, 3])  # 255 is no opcode
        self.assertEqual(run.normalise_xdv(data), pre(b"\0\0\0") + bytes([255, 1, 2, 3]))

    def test_252_inside_special_params_is_not_a_record(self):
        special = bytes([239, 3]) + b"a\xfcb"  # xxx1 holding a 252 byte
        data = pre() + special + POST
        self.assertEqual(run.normalise_xdv(data), pre(b"\0\0\0") + special + POST)
        self.assertEqual(run.native_font_files(data), [])

    def test_walks_set_glyphs_to_the_next_record(self):
        glyphs = bytes([253]) + bytes(4) + (1).to_bytes(2, "big") + bytes(10)
        got = run.normalise_xdv(pre() + glyphs + natrec(b"/d/F.otf") + POST)
        self.assertIn(bytes([5]) + b"F.otf", got)
        self.assertNotIn(b"/d/F.otf", got)

    def test_dvi_param_lengths(self):
        self.assertEqual(run._dvi_param_len(0, b"", 0), 0)
        self.assertEqual(run._dvi_param_len(138, b"", 0), 0)
        self.assertEqual(run._dvi_param_len(131, b"", 0), 4)
        self.assertEqual(run._dvi_param_len(139, b"", 0), 44)
        self.assertEqual(run._dvi_param_len(248, b"", 0), 28)
        self.assertEqual(run._dvi_param_len(239, bytes([5]) + b"hello", 0), 6)
        fnt = bytes([7]) + bytes(12) + bytes([2, 3]) + b"abcde"
        self.assertEqual(run._dvi_param_len(243, fnt, 0), 20)
        set_g = bytes(4) + (3).to_bytes(2, "big") + bytes(30)
        self.assertEqual(run._dvi_param_len(253, set_g, 0), 36)
        set_tg = (2).to_bytes(2, "big") + bytes(8) + (1).to_bytes(2, "big") + bytes(10)
        self.assertEqual(run._dvi_param_len(254, set_tg, 0), 22)
        for op in (247, 250, 251, 255):
            self.assertIsNone(run._dvi_param_len(op, b"", 0))


class FontFiles(unittest.TestCase):

    def test_native_font_files(self):
        data = pre() + natrec(b"/r/A.ttf") + natrec(b"/r/B.ttf") + POST
        self.assertEqual(run.native_font_files(data), [b"/r/A.ttf", b"/r/B.ttf"])
        self.assertEqual(run.native_font_files(b"junk"), [])
        self.assertEqual(run.native_font_files(pre() + bytes([252])), [])


class ReportLines(unittest.TestCase):
    """A report line that quotes a log line with bytes that are not UTF-8
    (read with `surrogateescape`, as run_case reads logs) is printed with
    escapes, not lost to UnicodeEncodeError (session F, 2026-11-15:
    `print("  " + m)` stopped a 467-document run at its 260th)."""

    def test_non_utf8_log_line(self):
        import io
        line = b" -> ^^\xce\x29^^A".decode("utf-8", "surrogateescape")
        strict = io.TextIOWrapper(io.BytesIO(), encoding="utf-8")  # as stdout is
        with self.assertRaises(UnicodeEncodeError):
            print("  reference: " + line, file=strict)
            strict.flush()
        raw = io.BytesIO()
        out = io.TextIOWrapper(raw, encoding="utf-8")
        latex.say("  reference: " + line, out)
        out.flush()
        self.assertTrue(raw.getvalue().endswith(b"  reference:  -> ^^\\udcce)^^A\n"))


class UnreadableFontPaths(unittest.TestCase):
    """TeX Live's freed-memory font path (beamertheme-focus's demo, 2026-11-16)
    is taken as equal to the candidate's path; nothing else is."""

    REQ = 'Requested font "Fira Math Regular/OT" at 10.94997pt'
    PATH = " -> /tl/fonts/opentype/public/firamath/FiraMath-Regular.otf"

    def test_garbage_accepted(self):
        garbage = b" -> ^^/^^_\xd6^^^".decode("utf-8", "surrogateescape")
        for ref in (garbage, " -> ", " -> ^^S^^^^F", " -> J=X)"):
            a, b = ["x", self.REQ, ref, "y"], ["x", self.REQ, self.PATH, "y"]
            self.assertEqual(latex.accept_unreadable_font_paths(a, b), 1, ref)
            self.assertEqual(a, b)

    def test_garbage_with_a_line_break(self):
        # focusdemo: ` -> ^^/^^_` then `^^\udcdb^^O3` on a line of its own
        a = ["x", self.REQ, " -> ^^/^^_", "^^\udcdb^^O3", "", "y", "z"]
        b = ["x", self.REQ, self.PATH, "", "y", "z"]
        self.assertEqual(latex.accept_unreadable_font_paths(a, b), 1)
        self.assertEqual(a, b)
        # a real line after it is kept
        a = ["x", self.REQ, " -> ^^/^^_", "\\foo.bar", "", "y", "z"]
        b = ["x", self.REQ, self.PATH, "", "y", "z"]
        self.assertEqual(latex.accept_unreadable_font_paths(a, b), 1)
        self.assertNotEqual(a, b)

    def test_real_differences_kept(self):
        cases = [
            # a file name on both sides
            (["x", self.REQ, " -> /other/FiraMath-Regular.otf"], ["x", self.REQ, self.PATH]),
            # another request before it
            (["x", 'Requested font "Other" at 10.0pt', " -> "], ["x", self.REQ, self.PATH]),
            # the candidate prints no path
            (["x", self.REQ, " -> ^^S"], ["x", self.REQ, " -> ^^T"]),
            # not after a request
            (["x", "y", " -> "], ["x", "y", self.PATH]),
        ]
        for a, b in cases:
            b0 = list(b)
            self.assertEqual(latex.accept_unreadable_font_paths(a, b), 0, a)
            self.assertEqual(b, b0)


class RunClock(unittest.TestCase):
    """A wall-clock date of the run (hyperxmp's `\\filemoddate{\\jobname.log}`,
    a ModDate of a file the run wrote) is taken as equal when both engines'
    dates fall in the run; any other date difference stays."""

    import calendar
    T = calendar.timegm((2026, 12, 25, 19, 54, 37, 0, 0, 0))
    W = (T - 10, T + 20)

    def test_xmp_and_pdf_dates_in_the_run(self):
        a = b"<rdf:li>2026-12-25T19:54:37Z</rdf:li> /ModDate (D:20261225195437Z)"
        b = b"<rdf:li>2026-12-25T19:54:51Z</rdf:li> /ModDate (D:20261225195446Z)"
        self.assertEqual(latex.accept_run_clock(a, b, self.W), (a, 2))
        la, lb = ["x", a.decode()], ["x", b.decode()]
        self.assertEqual(latex.accept_run_clock_lines(la, lb, self.W), 2)
        self.assertEqual(la, lb)

    def test_instance_id_after_a_date(self):
        iid = b"<xmpMM:InstanceID>uuid:%s</xmpMM:InstanceID>"
        u1, u2 = b"882675f2-6c46-47fd-9333-e46205fdcef2", b"ea333959-005f-47fd-8ef2-b1d182bb62bb"
        a = b"<xmp:CreateDate>2026-12-25T19:54:37</xmp:CreateDate>" + iid % u1
        b = b"<xmp:CreateDate>2026-12-25T19:54:41</xmp:CreateDate>" + iid % u2
        self.assertEqual(latex.accept_run_clock(a, b, self.W), (a, 2))
        # with no date taken, an InstanceID that differs stays
        a, b = iid % u1, iid % u2
        self.assertEqual(latex.accept_run_clock(a, b, self.W), (b, 0))

    def test_other_differences_kept(self):
        for a, b in (
            # outside the run: SOURCE_DATE_EPOCH's date, a fixed date
            (b"D:19700101000000Z", b"D:20261225195440Z"),
            (b"2026-12-25T19:54:40Z", b"2020-01-01T00:00:00Z"),
            # not a date at the same place
            (b"x 2026-12-25T19:54:37Z", b"2026-12-25T19:54:40Z x"),
            (b"D:20261225195437Z", b"D:20261225195437Q"),
        ):
            self.assertEqual(latex.accept_run_clock(a, b, self.W), (b, 0), (a, b))


class ReadLog(unittest.TestCase):
    """A log over the limit is not read (luwiantype's 16 GB log OOM-killed a
    run, 2026-11-16); its size is returned instead."""

    def test_limit(self):
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, "t.log")
            self.assertIsNone(latex.log_size_over(p))
            self.assertIsNone(latex.log_size_over(None))
            with open(p, "wb") as f:
                f.write(b"line \xce\n" * 10)
            self.assertIsNone(latex.log_size_over(p, limit=100))
            self.assertEqual(latex.log_size_over(p, limit=50), 70)
            # a log not read is compared as an empty one
            self.assertEqual(latex.read_log(None, d), latex.read_log(os.path.join(d, "none"), d))
            # REVIEW-5 #2546 (256 MiB while a log was read whole), raised for
            # the streamed read (#2555): the traced xeCJK logs are 0.3-0.5 GB
            self.assertLessEqual(latex.MAX_LOG_BYTES, 1 << 30)
            self.assertLessEqual(latex.MAX_LOG_DISK_BYTES, latex.MAX_LOG_BYTES)


class RunWatched(unittest.TestCase):
    """REVIEW-5 #2546: an engine whose log grows without bound is stopped
    (luwiantype wrote 16 GB to tmp/ before the timeout)."""

    def _run(self, code, timeout=30, limit=1 << 16):
        with tempfile.TemporaryDirectory() as d:
            logp = os.path.join(d, "t.log")
            return latex.run_watched([sys.executable, "-c", code, logp], logp, timeout,
                                     limit=limit, poll=0.05, cwd=d), logp

    def test_runaway_log_is_stopped(self):
        code = ("import sys,time\nf=open(sys.argv[1],'w')\n"
                "while True:\n f.write('x'*4096+'\\n'); f.flush(); time.sleep(0.001)")
        t = latex.time.time()
        got, _ = self._run(code)
        self.assertEqual(got, latex.RUNAWAY)
        self.assertLess(latex.time.time() - t, 20)

    def test_timeout(self):
        got, _ = self._run("import time; time.sleep(30)", timeout=0.3)
        self.assertEqual(got, "timeout")

    def test_exit_status(self):
        got, _ = self._run("import sys; open(sys.argv[1],'w').write('ok\\n'); sys.exit(3)")
        self.assertEqual(got, 3)

    def test_runaway_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            src = os.path.join(tmp, "t.tex")
            open(src, "w").close()
            calls = []

            def fake(cmd, logp, timeout, **kw):
                calls.append(cmd)
                return latex.RUNAWAY if "reference" in kw["cwd"] else 0
            with mock.patch.object(latex, "run_watched", fake), \
                    mock.patch.object(latex, "stage", lambda *a: os.makedirs(a[2], exist_ok=True)), \
                    mock.patch.object(latex, "link", lambda *a: "xelatex"), \
                    mock.patch.object(latex, "env_for", lambda *a: {}), \
                    mock.patch.object(latex.X, "compare_xdv", lambda *a: None):
                _, ok, msgs, _, _ = latex.run_case("t", {"reference": "r", "candidate": "c"},
                                                  {"reference": "", "candidate": ""}, tmp, 5, src)
            self.assertFalse(ok)
            self.assertIn("reference: runaway log, stopped past %d bytes" % latex.MAX_LOG_DISK_BYTES,
                          msgs)
            # the reference's traced pass is not run after a runaway first pass
            self.assertEqual(len(calls), 3)


class XetexTestSteps(unittest.TestCase):

    def test_known_tests(self):
        self.assertEqual(run.xetex_test_steps("bug73"),
                         [("bug73", ["-ini", "bug73"]), ("bug73", ["-fmt=bug73", "bug73"])])
        self.assertEqual(run.xetex_test_steps("ctrlsym"),
                         [("xe-basic", ["-ini", "-etex", "xe-basic"]),
                          ("xe-ctrlsym", ["-etex", "-fmt=xe-basic", "xe-ctrlsym"])])
        self.assertEqual(run.xetex_test_steps("filedump"), [("filedump", ["-ini", "filedump"])])


class SuiteCases(unittest.TestCase):

    def test_parses_suite_and_own_cases(self):
        with tempfile.TemporaryDirectory() as d:
            suite = os.path.join(d, "suite.txt")
            w(suite, "# comment\n\na\n b # trailing\n")
            own = os.path.join(d, "cases")
            os.mkdir(own)
            w(os.path.join(own, "x001.tex"))
            w(os.path.join(own, "notes.txt"))
            with mock.patch.object(run, "SUITE", suite), mock.patch.object(run, "OWN_CASES", own):
                self.assertEqual(run.suite_cases(), ["a", "b", "x001"])
            with mock.patch.object(run, "SUITE", os.path.join(d, "nope.txt")), \
                    mock.patch.object(run, "OWN_CASES", own):
                self.assertEqual(run.suite_cases(), ["x001"])

    def test_case_source_prefers_own(self):
        with tempfile.TemporaryDirectory() as d:
            own, lock = os.path.join(d, "own"), os.path.join(d, "lock")
            os.mkdir(own)
            os.mkdir(lock)
            w(os.path.join(own, "n.tex"))
            with mock.patch.object(run, "OWN_CASES", own), \
                    mock.patch.object(run, "LOCKSTEP_CASES", lock):
                self.assertEqual(run.case_source("n"), os.path.join(own, "n.tex"))
                self.assertEqual(run.case_source("m"), os.path.join(lock, "m.tex"))


class FontmatchParsing(unittest.TestCase):

    def test_unhat(self):
        self.assertEqual(fontmatch.unhat("caf^^c3^^a9"), "café")
        self.assertEqual(fontmatch.unhat("plain"), "plain")

    def _named(self, text):
        fh = tempfile.NamedTemporaryFile("w", suffix=".txt", delete=False)
        fh.write(text)
        fh.close()
        self.addCleanup(os.remove, fh.name)
        return fh.name

    def test_read_names(self):
        path = self._named("# c\n\nHelvetica\nTimes\t12 \n  # indented\nArial\tscaled 1200\n")
        self.assertEqual(fontmatch.read_names(path),
                         [("Helvetica", ""), ("Times", "12"), ("Arial", "scaled 1200")])

    def test_read_known(self):
        path = self._named("# c\n\nface\tSTIX Two Text Bold\nname\tN\t12\n")
        self.assertEqual(fontmatch.read_known(path),
                         {("face", "STIX Two Text Bold", ""), ("name", "N", "12")})
        self.assertEqual(fontmatch.read_known(os.path.join(HERE, "no-such-file.txt")), set())
        self.assertEqual(fontmatch.read_known(None), set())
        with self.assertRaises(SystemExit):
            fontmatch.read_known(self._named("size\tN\n"))


class PostambleFonts(unittest.TestCase):

    def _xdv(self, defs, q=15):
        body = pre(b"") + bytes([248]) + bytes(28) + b"".join(defs)
        return body + bytes([249]) + struct.pack(">I", q) + bytes([2]) + bytes([223] * 4)

    def test_native_fonts(self):
        path = b"/a/F.otf"
        rec = (bytes([252]) + struct.pack(">IiHB", 7, 655360, 0x1000, len(path))
               + path + struct.pack(">I", 2) + struct.pack(">I", 100))
        fnt = bytes([243, 5]) + bytes(12) + bytes([1, 2]) + b"d" + b"ef"
        self.assertEqual(fontmatch.native_fonts(self._xdv([fnt, rec])),
                         [(7, 655360, 0x1000, "/a/F.otf", 2)])
        with self.assertRaises(ValueError):
            fontmatch.native_fonts(b"nope")
        with self.assertRaises(ValueError):
            fontmatch.native_fonts(self._xdv([], q=16))


class LatexCases(unittest.TestCase):

    def test_doc_arg(self):
        # every run starts with the pinned seed (DESIGN.md §4.5)
        seed = "\\setrandomseed 1\\relax"
        self.assertEqual(latex.SEED, seed)
        self.assertEqual(latex.doc_arg("m", {}, False), seed + "\\input{m.tex}")
        self.assertEqual(latex.doc_arg("m", {"firstline": "\\A"}, False), seed + "\\A\\input{m.tex}")
        self.assertEqual(latex.doc_arg("m", {}, True), seed + latex.TRACE_PREFIX["full"] + "\\input{m}")
        self.assertEqual(latex.doc_arg("m", {"firstline": "\\A", "trace": "boxes"}, True),
                         seed + latex.TRACE_PREFIX["boxes"] + "\\A\\input{m}")

    def test_find_cases(self):
        with tempfile.TemporaryDirectory() as d:
            w(os.path.join(d, "a.tex"))
            os.mkdir(os.path.join(d, "b"))
            w(os.path.join(d, "b", "b.tex"))
            w(os.path.join(d, "c.txt"))
            os.mkdir(os.path.join(d, "e"))
            w(os.path.join(d, "e", "other.tex"))
            self.assertEqual(latex.find_cases([d]),
                             {"a": os.path.join(d, "a.tex"), "b": os.path.join(d, "b")})

    def test_stage(self):
        with tempfile.TemporaryDirectory() as d:
            src = os.path.join(d, "n.tex")
            w(src, "tex")
            out = os.path.join(d, "out")
            latex.stage(src, "n", out)
            self.assertEqual(r(os.path.join(out, "n.tex")), "tex")
            c = os.path.join(d, "c")
            os.mkdir(c)
            w(os.path.join(c, "c.tex"), "tex")
            w(os.path.join(c, "extra.sty"), "sty")
            w(os.path.join(c, latex.META), "{}")
            w(os.path.join(c, "expect.json"), "{}")
            latex.stage(c, "c", os.path.join(d, "out2"))
            self.assertEqual(sorted(os.listdir(os.path.join(d, "out2"))), ["c.tex", "extra.sty"])

    def test_read_log_matches_whole_normalise(self):
        """read_log (a piece at a time, #2540) gives exactly the lines and
        first error that normalising the whole log gives, at any chunk and
        piece size: paths, banner, dates, the timer mask across pieces, CR
        bytes, invalid UTF-8, CJK text and the final newline."""
        with tempfile.TemporaryDirectory() as d:
            body = "\n".join([
                "This is XeTeX, Version 3.141592653-2.6-0.999998 (TeX Live 2026)",
                "**%s/.bin/xetex was here, then %s/x.tex" % (d, d),
                "%s/.lockstep-bin-0123456789ab/pdftex: warning" % d,
                " 16 NOV 2026 03:10", "! First error.", "! Second error.",
                "{into \\pdf@elapsedtime=\\pdfelapsedtime}",
                "~.\\stamp ->\\edef \\st {\\the \\pdf@elapsedtime }",
                "{\\edef}", "{changing \\st=undefined}", "{into \\st=macro:->1234}",
                "~.\\st ->1234", "{\\count255}", "{changing \\count255=92}",
                "{into \\count255=93}", "CR\r", "", "中文 \\XeTeXcharclass",
            ] * 5)
            logp = os.path.join(d, "n.log")
            for tail in (b"", b"\n", b"\xe4\xb8\n\xff"):
                data = body.encode() + tail
                with open(logp, "wb") as f:
                    f.write(data)
                whole = data.decode("utf-8", "surrogateescape")
                want = run.normalise(whole, d).split("\n")
                self.assertIn("<HASH>", "\n".join(want))
                self.assertIn("<XETEX>", "\n".join(want))
                for chunk, piece in ((1, 1), (7, 16), (64, 200), (1 << 22, 1 << 20)):
                    err, got = latex.read_log(logp, d, chunk=chunk, piece=piece)
                    self.assertEqual(got, want, (tail, chunk, piece))
                    self.assertEqual(err, "! First error.")
            self.assertEqual(latex.read_log(os.path.join(d, "missing.log"), d),
                             (None, run.normalise("", d).split("\n")))


if __name__ == "__main__":
    unittest.main()
