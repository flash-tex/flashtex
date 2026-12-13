"""The XDV walk of the precision check. (python3 -m unittest discover -s
tools/xetex-pdfparity -p 'test_precision.py')"""
import os
import struct
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from precision import xdv_glyphs  # noqa: E402


def xdv(body):
    pre = bytes([247, 7]) + struct.pack(">III", 25400000, 473628672, 1000) + b"\x00"
    bop = bytes([139]) + bytes(44)
    font = bytes([252]) + struct.pack(">IIH", 1, 10 << 16, 0) + bytes([1]) + b"F" + bytes(4)
    return pre + bop + font + bytes([171 + 1]) + body + bytes([140, 248])


class XdvWalk(unittest.TestCase):
    def glyphs(self, body):
        with tempfile.NamedTemporaryFile(suffix=".xdv", delete=False) as f:
            f.write(xdv(body))
        try:
            pages, _ = xdv_glyphs(f.name)
        finally:
            os.unlink(f.name)
        return [(g[0], g[1], g[2]) for g in pages[0]]

    def test_glyphs_and_text_and_glyphs(self):
        # 253: width, count, positions, glyph ids
        glyphs = bytes([253]) + struct.pack(">iH", 1000, 1) + struct.pack(">iiH", 0, 0, 7)
        # 254 (\XeTeXgenerateactualtext): UTF-16 text, then the same
        text = bytes([254]) + struct.pack(">H", 2) + "ab".encode("utf-16-be")
        text += struct.pack(">iH", 500, 2) + struct.pack(">iiiiHH", 0, 0, 300, 0, 8, 9)
        self.assertEqual(
            self.glyphs(glyphs + text),
            [(0, 0, 7), (1000, 0, 8), (1300, 0, 9)],
        )


if __name__ == "__main__":
    unittest.main()
