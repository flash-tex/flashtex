#!/usr/bin/env python3
"""Real-sized xelatex documents for typing in Unicode mode (lane xe-incr):
one directory with a `main.tex` each, for `unicode.py HOST DIR/NAME`.

usage: genxe.py OUTDIR

* `xecjk`: a `report` of about 45 pages with xeCJK (TeX Live's Fandol fonts), a
  table of contents, equations and cross-references.
* `ctex`: a `ctexrep` of about 45 pages with the macOS fontset (the system's Songti,
  Heiti and Kaiti: macOS only).
* `fontspec-sys`: about 20 pages in system fonts (Georgia, Helvetica Neue's
  `.ttc`, Menlo: macOS) and TeX Live OpenType fonts by file name.
* `rtl-en`: polyglossia, English with Arabic (Amiri) and Hebrew (FreeSerif)
  paragraphs and inline runs (bidi).
* `rtl-ar`: polyglossia with Arabic the main language, English paragraphs.
* `beamer`: a beamer deck of about 100 pages (Madrid) with fontspec, unicode-math and
  three overlays a frame.

Fonts go by file name where TeX Live has them: TeX Live's xelatex on macOS
finds only the system's fonts by name.
"""
import os
import random
import sys

ZH = ("汉字是世界上最古老的文字之一。中文排版需要处理标点挤压、中西文间距等问题。"
      "本文讨论排版系统的设计与实现，包括字体选择、断行算法与页面布局。"
      "English words mixed with 中文字符 and numbers 2026 年。“引号”、《书名号》，句号。"
      "逗号，顿号、分号；冒号：问号？叹号！")
EN = ("The quick brown fox jumps over the lazy dog while typesetting systems balance glue, "
      "penalties and boxes across the paragraph. Ligatures like fi, fl, ffi and kerning pairs "
      "such as AV, To and Wa appear throughout. ")
AR = ("النص العربي يكتب من اليمين إلى اليسار، ويحتاج إلى خطوط تدعم التشكيل والربط بين الحروف. "
      "هذه فقرة تجريبية لاختبار التنضيد. ")
HE = "טקסט עברי נכתב מימין לשמאל, ודורש גופנים התומכים בניקוד. זוהי פסקה לבדיקת העימוד. "


def xecjk(rng):
    b = [r"""\documentclass[12pt]{report}
\usepackage{xeCJK}
\usepackage{amsmath}
\usepackage{hyperref}
\title{排版系统的设计与实现}\author{张三}\date{2026年}
\begin{document}
\maketitle
\tableofcontents
"""]
    for c in range(1, 7):
        b.append("\\chapter{第%d章 研究内容}\n" % c)
        for s in range(1, 5):
            b.append("\\section{第%d节 方法与分析}\n" % s)
            for _ in range(4):
                b.append(ZH * rng.randint(2, 4)
                         + " \\textbf{重点}与\\textit{斜体}，公式 $E=mc^%d$ 见式~(\\ref{eq%d%d})。\n\n" % (c, c, s))
            b.append("\\begin{equation}\\label{eq%d%d} \\int_0^%d x^%d\\,dx = \\frac{%d^%d}{%d}\\end{equation}\n"
                     % (c, s, c, s, c, s + 1, s + 1))
    b.append("\\end{document}\n")
    return ''.join(b)


def ctex(rng):
    b = [r"""\documentclass[fontset=mac,zihao=-4]{ctexrep}
\usepackage{amsmath}
\usepackage{hyperref}
\title{排版系统的设计与实现}\author{李四}\date{2026年12月}
\begin{document}
\maketitle
\tableofcontents
"""]
    for c in range(1, 6):
        b.append("\\chapter{研究内容之%d}\n" % c)
        for s in range(1, 5):
            b.append("\\section{方法与分析}\\label{sec%d%d}\n" % (c, s))
            for _ in range(4):
                b.append(ZH * rng.randint(2, 4)
                         + "\\textbf{重点}与\\emph{强调}，\\textsf{黑体}和\\textit{楷体}，"
                           "见第~\\ref{sec%d%d}~节与式~(\\ref{eq%d%d})。\n\n" % (c, s, c, s))
            b.append("\\begin{equation}\\label{eq%d%d} \\sum_{k=1}^{%d} k^%d = \\frac{%d^%d}{%d}\\end{equation}\n"
                     % (c, s, c, s, c, s + 1, s + 1))
    b.append("\\end{document}\n")
    return ''.join(b)


def fontspec_sys(rng):
    b = [r"""\documentclass[11pt]{article}
\usepackage{fontspec}
\setmainfont{Georgia}
\setsansfont{Helvetica Neue}
\setmonofont{Menlo}
\newfontfamily\gyre{texgyretermes-regular.otf}
\newfontfamily\libertinus{LibertinusSerif-Regular.otf}
\usepackage{hyperref}
\title{System and \TeX\ Live fonts}\author{FlashTeX}\date{13 December 2026}
\begin{document}\maketitle
"""]
    for s in range(1, 13):
        b.append("\\section{Section %d}\\label{s%d}\n" % (s, s))
        for _ in range(5):
            b.append(EN * rng.randint(2, 5)
                     + "\\emph{Emphasis}, \\textbf{bold}, \\textsf{sans}, \\texttt{mono}, {\\gyre Termes by name} "
                       "and {\\libertinus Libertinus by file}; see section~\\ref{s%d}.\n\n" % s)
    b.append("\\end{document}\n")
    return ''.join(b)


def rtl_en(rng):
    b = [r"""\documentclass{article}
\usepackage{fontspec}
\usepackage{polyglossia}
\setdefaultlanguage{english}
\setotherlanguages{arabic,hebrew}
\setmainfont{FreeSerif.otf}[BoldFont=FreeSerifBold.otf,ItalicFont=FreeSerifItalic.otf]
\newfontfamily\arabicfont{Amiri-Regular.ttf}[Script=Arabic,BoldFont=Amiri-Bold.ttf]
\newfontfamily\hebrewfont{FreeSerif.otf}[Script=Hebrew]
\begin{document}
"""]
    for s in range(1, 11):
        b.append("\\section{Part %d}\n" % s)
        for _ in range(3):
            b.append(EN * rng.randint(2, 3) + "\n\n")
            b.append("\\begin{Arabic}\n" + AR * rng.randint(3, 6) + "\n\\end{Arabic}\n\n")
            b.append("\\begin{hebrew}\n" + HE * rng.randint(3, 6) + "\n\\end{hebrew}\n\n")
            b.append("Mixed: \\textarabic{" + AR[:40] + "} and \\texthebrew{" + HE[:30] + "} inline.\n\n")
    b.append("\\end{document}\n")
    return ''.join(b)


def rtl_ar(rng):
    b = [r"""\documentclass{article}
\usepackage{fontspec}
\usepackage{polyglossia}
\setdefaultlanguage{arabic}
\setotherlanguage{english}
\setmainfont{Amiri-Regular.ttf}[Script=Arabic,BoldFont=Amiri-Bold.ttf]
\newfontfamily\englishfont{FreeSerif.otf}
\begin{document}
"""]
    for s in range(1, 11):
        b.append("\\section{الجزء %d}\n" % s)
        for _ in range(4):
            b.append(AR * rng.randint(4, 8) + "\n\n")
        b.append("\\begin{english}\n" + EN * 2 + "\n\\end{english}\n\n")
    b.append("\\end{document}\n")
    return ''.join(b)


FRAME = r"""\begin{frame}{Frame %d}
\begin{itemize}
\item<1-> First point, with “quotes” and an em dash — here.
\item<2-> Second: $∑_{k=1}^{n} k = \frac{n(n+1)}{2}$.
\item<3-> Third, \alert{alerted}.
\end{itemize}
\begin{block}{Definition} A set $A ⊆ ℝ$ is open when every point has a neighbourhood in $A$.\end{block}
\end{frame}
"""


def beamer(rng):
    b = [r"""\documentclass{beamer}
\usetheme{Madrid}
\usepackage{fontspec}
\usepackage{unicode-math}
\setsansfont{texgyreheros-regular.otf}[BoldFont=texgyreheros-bold.otf,ItalicFont=texgyreheros-italic.otf]
\setmathfont{latinmodern-math.otf}
\title{A Unicode deck}\author{FlashTeX}\date{13 December 2026}
\begin{document}
\begin{frame}\titlepage\end{frame}
"""]
    for i in range(1, 31):
        if i % 10 == 1:
            b.append("\\section{Part %d}\n" % (i // 10 + 1))
        b.append(FRAME % i)
        if i % 3 == 0:
            b.append("\\begin{frame}{Prose %d}\n" % i + EN * 2 + "\n\\end{frame}\n")
    b.append("\\end{document}\n")
    return ''.join(b)


DOCS = {'xecjk': xecjk, 'ctex': ctex, 'fontspec-sys': fontspec_sys, 'rtl-en': rtl_en,
        'rtl-ar': rtl_ar, 'beamer': beamer}


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    for name, make in DOCS.items():
        d = os.path.join(sys.argv[1], name)
        os.makedirs(d, exist_ok=True)
        with open(os.path.join(d, 'main.tex'), 'w', encoding='utf-8') as f:
            f.write(make(random.Random(name)))


if __name__ == '__main__':
    main()
