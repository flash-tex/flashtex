#!/usr/bin/env python3
"""Writes the templates of `flashtex new` (crates/flashtex-build/templates)
as Swift, for the Mac app's New Project. Run it after changing one; the test
`the_mac_app_has_the_same_templates` (crates/flashtex-build/tests/new.rs)
fails until then."""

from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FROM = ROOT / "crates/flashtex-build/templates"
TO = ROOT / "apps/mac/Sources/FlashTeXEditorCore/PaperTemplates.swift"

out = '''// Written by scripts/gen-paper-templates.py from crates/flashtex-build/templates:
// change those, not this.

/// The templates of `flashtex new`: each a folder's files, main.tex first,
/// with `{{title}}` and `{{author}}` where those go.
public enum PaperTemplates {
    public struct File: Sendable {
        public let path: String
        public let text: String
    }

    public static let all: [String: [File]] = [
'''
for folder in sorted(p for p in FROM.iterdir() if p.is_dir()):
    files = sorted(p for p in folder.rglob("*") if p.is_file())
    files.sort(key=lambda p: p.name != "main.tex")
    out += f'        "{folder.name}": [\n'
    for f in files:
        text = f.read_text(encoding="utf-8")
        assert '"""' not in text and "\\#" not in text and text.endswith("\n"), f
        # (the last line's end is not part of a literal: an empty line is)
        out += f'            File(path: "{f.relative_to(folder).as_posix()}", text: #"""\n{text}\n"""#),\n'
    out += "        ],\n"
out += "    ]\n}\n"
TO.write_text(out, encoding="utf-8")
