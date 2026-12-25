// Written by scripts/gen-paper-templates.py from crates/flashtex-build/templates:
// change those, not this.

/// The templates of `flashtex new`: each a folder's files, main.tex first,
/// with `{{title}}` and `{{author}}` where those go.
public enum PaperTemplates {
    public struct File: Sendable {
        public let path: String
        public let text: String
    }

    public static let all: [String: [File]] = [
        "article": [
            File(path: "main.tex", text: #"""
\documentclass[11pt]{article}

\usepackage[T1]{fontenc}
\usepackage{lmodern}
\usepackage{microtype}
\usepackage[margin=1in]{geometry}
\usepackage{amsmath,amssymb}
\usepackage{graphicx}
\usepackage{booktabs}
\usepackage{caption}
\usepackage[round]{natbib}
\usepackage[hidelinks]{hyperref}

\title{{{title}}}
\author{{{author}}}
\date{\today}

\begin{document}

\maketitle

\begin{abstract}
  Say in a few sentences what the question is, what you did, and what you
  found.
\end{abstract}

\section{Introduction}\label{sec:introduction}

What is the question, and why does it matter? A work is cited in the text as
\citet{knuth1984}, or in brackets \citep{knuth1984}. The works themselves are in
\texttt{refs.bib}.

\section{Methods}\label{sec:methods}

An equation gets a number, and a label to refer to it by:
\begin{equation}\label{eq:mean}
  \bar{x} = \frac{1}{n} \sum_{i=1}^{n} x_i .
\end{equation}

\section{Results}\label{sec:results}

Table~\ref{tab:results} has the means of Equation~\eqref{eq:mean}. For a figure,
put the picture next to this file and take the percent signs away below.

\begin{table}[ht]
  \centering
  \caption{What the table shows.}\label{tab:results}
  \begin{tabular}{lrr}
    \toprule
    Group & $n$ & Mean \\
    \midrule
    First & 12 & 3.4 \\
    Second & 15 & 2.9 \\
    \bottomrule
  \end{tabular}
\end{table}

% \begin{figure}[ht]
%   \centering
%   \includegraphics[width=0.7\textwidth]{figure.pdf}
%   \caption{What the figure shows.}\label{fig:results}
% \end{figure}

\section{Conclusion}\label{sec:conclusion}

What follows from Section~\ref{sec:results}, and what is still open?

\bibliographystyle{plainnat}
\bibliography{refs}

\end{document}

"""#),
            File(path: "refs.bib", text: #"""
@article{knuth1984,
  author  = {Donald E. Knuth},
  title   = {Literate Programming},
  journal = {The Computer Journal},
  year    = {1984},
  volume  = {27},
  number  = {2},
  pages   = {97--111},
  doi     = {10.1093/comjnl/27.2.97},
}

"""#),
        ],
        "conference": [
            File(path: "main.tex", text: #"""
\documentclass[conference]{IEEEtran}

\usepackage[T1]{fontenc}
\usepackage{microtype}
\usepackage{amsmath,amssymb}
\usepackage{graphicx}
\usepackage{booktabs}
\usepackage{cite}
\usepackage[hidelinks]{hyperref}

\title{{{title}}}
\author{%
  \IEEEauthorblockN{{{author}}}
  \IEEEauthorblockA{Department, University\\City, Country\\
    \texttt{name@example.org}}
  % \and
  % \IEEEauthorblockN{Second Author}
  % \IEEEauthorblockA{Department, University\\City, Country}
}

\begin{document}

\maketitle

\begin{abstract}
  Say in a few sentences what the question is, what you did, and what you
  found.
\end{abstract}

\section{Introduction}\label{sec:introduction}

What is the question, and why does it matter? Works are cited by
number~\cite{knuth1984}, and are in \texttt{refs.bib}.

\section{Approach}\label{sec:approach}

An equation gets a number, and a label to refer to it by:
\begin{equation}\label{eq:mean}
  \bar{x} = \frac{1}{n} \sum_{i=1}^{n} x_i .
\end{equation}

\section{Evaluation}\label{sec:evaluation}

Table~\ref{tab:results} has the means of~\eqref{eq:mean}. A \texttt{figure*} or
a \texttt{table*} goes across both columns.

\begin{table}[ht]
  \centering
  \caption{What the table shows}\label{tab:results}
  \begin{tabular}{lrr}
    \toprule
    Method & $n$ & Mean \\
    \midrule
    Ours & 12 & 3.4 \\
    Baseline & 15 & 2.9 \\
    \bottomrule
  \end{tabular}
\end{table}

% \begin{figure}[ht]
%   \centering
%   \includegraphics[width=\columnwidth]{figure.pdf}
%   \caption{What the figure shows.}\label{fig:results}
% \end{figure}

\section{Conclusion}\label{sec:conclusion}

What follows from Section~\ref{sec:evaluation}, and what is still open?

\bibliographystyle{IEEEtran}
\bibliography{refs}

\end{document}

"""#),
            File(path: "refs.bib", text: #"""
@article{knuth1984,
  author  = {Donald E. Knuth},
  title   = {Literate Programming},
  journal = {The Computer Journal},
  year    = {1984},
  volume  = {27},
  number  = {2},
  pages   = {97--111},
  doi     = {10.1093/comjnl/27.2.97},
}

"""#),
        ],
        "cv": [
            File(path: "main.tex", text: #"""
\documentclass[11pt]{article}

\usepackage[T1]{fontenc}
\usepackage{lmodern}
\usepackage{microtype}
\usepackage[margin=0.9in]{geometry}
\usepackage{enumitem}
\usepackage{titlesec}
\usepackage[hidelinks]{hyperref}

\pagestyle{empty}
\setlength{\parindent}{0pt}
\setlist[itemize]{nosep, leftmargin=1.2em, topsep=2pt}
\titleformat{\section}{\large\bfseries}{}{0pt}{}[\titlerule]
\titlespacing*{\section}{0pt}{14pt}{8pt}

% \entry{what}{when}{where}
\newcommand{\entry}[3]{%
  \textbf{#1}\hfill #2\par
  \emph{#3}\par
}

\begin{document}

\begin{center}
  {\LARGE\bfseries {{author}}\par}
  \vspace{4pt}
  \href{mailto:name@example.org}{name@example.org} $\cdot$
  \href{https://example.org}{example.org} $\cdot$
  City, Country
\end{center}

\section{Experience}

\entry{What you were}{2022--now}{Where, City}
\begin{itemize}
  \item What you did, and what came of it.
  \item A number says more than an adjective.
\end{itemize}

\medskip
\entry{What you were before}{2019--2022}{Where, City}
\begin{itemize}
  \item What you did, and what came of it.
\end{itemize}

\section{Education}

\entry{Degree, Subject}{2015--2019}{University, City}

\section{Publications}

\begin{itemize}
  \item {{author}}. \emph{The title of the paper}. Journal, 2024.
\end{itemize}

\section{Skills}

\textbf{Languages:} English, \dots\\
\textbf{Programs:} \LaTeX, \dots

\end{document}

"""#),
        ],
        "homework": [
            File(path: "main.tex", text: #"""
\documentclass[11pt]{article}

\usepackage[T1]{fontenc}
\usepackage{lmodern}
\usepackage{microtype}
\usepackage[margin=1in]{geometry}
\usepackage{amsmath,amssymb,amsthm}
\usepackage[shortlabels]{enumitem}
\usepackage{fancyhdr}

\newcommand{\N}{\mathbb{N}}
\newcommand{\Z}{\mathbb{Z}}
\newcommand{\Q}{\mathbb{Q}}
\newcommand{\R}{\mathbb{R}}

% \begin{problem} numbers itself; \begin{problem}[3.14] has the book's number.
\newcounter{problem}
\newenvironment{problem}[1][]{%
  \refstepcounter{problem}%
  \if\relax\detokenize{#1}\relax
  \subsection*{Problem \theproblem}%
  \else
  \subsection*{Problem #1}%
  \fi
}{}
\newenvironment{solution}{\begin{proof}[Solution]}{\end{proof}}

\title{{{title}}}
\author{{{author}}}
\date{\today}

\pagestyle{fancy}
\setlength{\headheight}{14pt}
\lhead{{{author}}}
\rhead{{{title}}}

\begin{document}

\maketitle

\begin{problem}
  Show that the sum of two even numbers is even.
\end{problem}

\begin{solution}
  Let $a = 2m$ and $b = 2n$ with $m, n \in \Z$. Then
  \begin{align*}
    a + b &= 2m + 2n \\
    &= 2(m + n) ,
  \end{align*}
  which is even, since $m + n \in \Z$.
\end{solution}

\begin{problem}
  Let $f \colon \R \to \R$ be given by $f(x) = x^2$.
  \begin{enumerate}[(a)]
    \item Is $f$ continuous?
    \item Is $f$ injective?
  \end{enumerate}
\end{problem}

\begin{solution}
  \begin{enumerate}[(a)]
    \item Yes.
    \item No: $f(-1) = f(1)$. \qedhere
  \end{enumerate}
\end{solution}

\end{document}

"""#),
        ],
        "letter": [
            File(path: "main.tex", text: #"""
\documentclass[11pt]{letter}

\usepackage[T1]{fontenc}
\usepackage{lmodern}
\usepackage{microtype}
\usepackage[margin=1in]{geometry}

\address{1 Your Street\\Your City}
\signature{{{author}}}
\date{\today}

\begin{document}

\begin{letter}{Their Name\\1 Their Street\\Their City}

  \opening{Dear Their Name,}

  \textbf{{{title}}}

  Say first what the letter is about, then what you ask for.

  \closing{Yours sincerely,}

  % \encl{What is with the letter}

\end{letter}

\end{document}

"""#),
        ],
        "notes": [
            File(path: "main.tex", text: #"""
\documentclass[11pt]{article}

\usepackage[T1]{fontenc}
\usepackage{lmodern}
\usepackage{microtype}
\usepackage[margin=1in]{geometry}
\usepackage{amsmath,amssymb,amsthm}
\usepackage[hidelinks]{hyperref}

\newtheorem{theorem}{Theorem}[section]
\newtheorem{lemma}[theorem]{Lemma}
\newtheorem{corollary}[theorem]{Corollary}
\theoremstyle{definition}
\newtheorem{definition}[theorem]{Definition}
\newtheorem{example}[theorem]{Example}
\theoremstyle{remark}
\newtheorem*{remark}{Remark}

\newcommand{\N}{\mathbb{N}}
\newcommand{\Z}{\mathbb{Z}}
\newcommand{\Q}{\mathbb{Q}}
\newcommand{\R}{\mathbb{R}}

% \lecture{topic}{date}
\newcommand{\lecture}[2]{\section{#1}\noindent\emph{#2}\par\medskip}

\title{{{title}}}
\author{{{author}}}
\date{}

\begin{document}

\maketitle
\tableofcontents

\lecture{Groups}{Week 1}

\begin{definition}\label{def:group}
  A \emph{group} is a set $G$ with an associative operation, a neutral element
  $e$, and an inverse $g^{-1}$ of each $g \in G$.
\end{definition}

\begin{example}
  $(\Z, +)$ is a group, and $(\N, +)$ is not.
\end{example}

\begin{lemma}\label{lem:neutral}
  The neutral element of a group is unique.
\end{lemma}

\begin{proof}
  If $e$ and $e'$ are both neutral, then $e = e e' = e'$.
\end{proof}

\lecture{Homomorphisms}{Week 2}

\begin{theorem}\label{thm:kernel}
  The kernel of a homomorphism is a normal subgroup.
\end{theorem}

\begin{remark}
  This uses Lemma~\ref{lem:neutral} for groups as in
  Definition~\ref{def:group}.
\end{remark}

\end{document}

"""#),
        ],
        "poster": [
            File(path: "main.tex", text: #"""
\documentclass{article}

% A1 upright; for A0: paperwidth=841mm, paperheight=1189mm and fontsize=34pt.
\usepackage[paperwidth=594mm,paperheight=841mm,margin=30mm]{geometry}
\usepackage[T1]{fontenc}
\usepackage{lmodern}
\usepackage[fontsize=24.88pt]{scrextend}
\usepackage[nopatch=footnote]{microtype}
\usepackage{amsmath,amssymb}
\usepackage{graphicx}
\usepackage{booktabs}
\usepackage{multicol}
\usepackage{tcolorbox}

% (sums and brackets grow with the text)
\DeclareFontFamily{OMX}{lmex}{}
\DeclareFontShape{OMX}{lmex}{m}{n}{<-> lmex10}{}

\definecolor{main}{HTML}{1F4E79}

\renewcommand{\familydefault}{\sfdefault}
\pagestyle{empty}
\setlength{\parindent}{0pt}
\setlength{\parskip}{0.5em}
\setlength{\columnsep}{20mm}

% \begin{panel}{heading}: one box of the poster
\newtcolorbox{panel}[1]{
  colback=white, colframe=main, coltitle=white, title={\strut #1},
  fonttitle=\Large\bfseries, arc=4mm, boxrule=1.5pt,
  left=10mm, right=10mm, top=8mm, bottom=8mm, toptitle=3mm, bottomtitle=3mm,
  before skip=0pt, after skip=15mm,
}

\begin{document}

\begin{tcolorbox}[
  colback=main, colframe=main, coltext=white, arc=4mm, halign=center,
  top=15mm, bottom=15mm, after skip=20mm,
  ]
  {\fontsize{64}{76}\selectfont\bfseries {{title}}\par}
  \vspace{10mm}
  {\LARGE {{author}}\par}
  \vspace{4mm}
  {\Large Department, University\par}
\end{tcolorbox}

\begin{multicols}{2}

  \begin{panel}{The question}
    What is it, and why does it matter? Someone who walks past reads this and
    the title.
  \end{panel}

  \begin{panel}{What we did}
    \begin{itemize}
      \item Say it in a few short points.
      \item A picture says more than a paragraph.
    \end{itemize}
    \[
    \bar{x} = \frac{1}{n} \sum_{i=1}^{n} x_i
    \]
  \end{panel}

  \begin{panel}{What we found}
    \centering
    \begin{tabular}{lrr}
      \toprule
      Group & $n$ & Mean \\
      \midrule
      First & 12 & 3.4 \\
      Second & 15 & 2.9 \\
      \bottomrule
    \end{tabular}

    % \includegraphics[width=\linewidth]{figure.pdf}
  \end{panel}

  \begin{panel}{What to remember}
    The one thing they should take home.

    \texttt{name@example.org}
  \end{panel}

\end{multicols}

\end{document}

"""#),
        ],
        "talk": [
            File(path: "main.tex", text: #"""
\documentclass[aspectratio=169]{beamer}

\usepackage[T1]{fontenc}
\usepackage{lmodern}
\usepackage{booktabs}

\setbeamertemplate{navigation symbols}{}
\setbeamertemplate{footline}[frame number]

\title{{{title}}}
\author{{{author}}}
\institute{Department, University}
\date{\today}

\begin{document}

\begin{frame}
  \titlepage
\end{frame}
\note{A \texttt{\textbackslash note} is for the speaker: it is shown beside the
  slides while you present them, and not on them.}

\section{The question}

\begin{frame}{One idea a slide}
  \begin{itemize}
    \item<1-> What is the question?
    \item<2-> Why does it matter?
    \item<3-> What did others try?
  \end{itemize}
\end{frame}
\note{These come one after the other.}

\section{What we found}

\begin{frame}{The result}
  \begin{columns}
    \begin{column}{0.5\textwidth}
      \begin{block}{In a sentence}
        Say it as you would to a friend.
      \end{block}
      \[
      \bar{x} = \frac{1}{n} \sum_{i=1}^{n} x_i
      \]
    \end{column}
    \begin{column}{0.4\textwidth}
      \centering
      \begin{tabular}{lr}
        \toprule
        Group & Mean \\
        \midrule
        First & 3.4 \\
        \alert<2>{Second} & \alert<2>{2.9} \\
        \bottomrule
      \end{tabular}
    \end{column}
  \end{columns}
\end{frame}

\begin{frame}{What to remember}
  \begin{enumerate}
    \item The one thing they should take home.
    \item What comes next.
  \end{enumerate}

  \bigskip
  \centering
  Thank you! \texttt{name@example.org}
\end{frame}

\end{document}

"""#),
        ],
        "thesis": [
            File(path: "main.tex", text: #"""
\documentclass[11pt,a4paper]{report}

\usepackage[T1]{fontenc}
\usepackage{lmodern}
\usepackage{microtype}
\usepackage[margin=3cm]{geometry}
\usepackage{setspace}
\usepackage{amsmath,amssymb,amsthm}
\usepackage{graphicx}
\usepackage{booktabs}
\usepackage{caption}
\usepackage[round]{natbib}
\usepackage[hidelinks]{hyperref}

\newtheorem{theorem}{Theorem}[chapter]
\newtheorem{lemma}[theorem]{Lemma}
\theoremstyle{definition}
\newtheorem{definition}[theorem]{Definition}

\title{{{title}}}
\author{{{author}}}
\date{\today}

% While one chapter is written, only it need be typeset:
% \includeonly{chapters/introduction}

\begin{document}

\pagenumbering{Alph} % (a page number is not used twice)
\begin{titlepage}
  \centering
  \vspace*{3cm}
  {\LARGE\bfseries {{title}}\par}
  \vspace{2cm}
  {\Large {{author}}\par}
  \vfill
  A thesis submitted for the degree of\\
  Doctor of Philosophy\par
  \vspace{1cm}
  Department, University\par
  \vspace{1cm}
  \today
\end{titlepage}

\pagenumbering{roman}
\onehalfspacing

\include{chapters/abstract}

\tableofcontents

\cleardoublepage
\pagenumbering{arabic}

\include{chapters/introduction}
\include{chapters/background}
\include{chapters/results}
\include{chapters/conclusion}

\appendix
\include{chapters/appendix}

\cleardoublepage
\phantomsection
\addcontentsline{toc}{chapter}{\bibname}
\bibliographystyle{plainnat}
\bibliography{refs}

\end{document}

"""#),
            File(path: "chapters/abstract.tex", text: #"""
\chapter*{Abstract}

Say in a page or less what the question is, what you did, and what you found.

\chapter*{Acknowledgements}

Thank the people who helped.

"""#),
            File(path: "chapters/appendix.tex", text: #"""
\chapter{Data}\label{ch:data}

What a reader may want to look up, but not read on the way.

"""#),
            File(path: "chapters/background.tex", text: #"""
\chapter{Background}\label{ch:background}

What was known before? A work is cited in the text as \citet{knuth1984}, or in
brackets \citep{knuth1984}. The works themselves are in \texttt{refs.bib}.

\begin{definition}\label{def:mean}
  The \emph{mean} of $x_1, \dots, x_n$ is
  \begin{equation}\label{eq:mean}
    \bar{x} = \frac{1}{n} \sum_{i=1}^{n} x_i .
  \end{equation}
\end{definition}

"""#),
            File(path: "chapters/conclusion.tex", text: #"""
\chapter{Conclusion}\label{ch:conclusion}

What follows from Theorem~\ref{thm:first}, and what is still open?

"""#),
            File(path: "chapters/introduction.tex", text: #"""
\chapter{Introduction}\label{ch:introduction}

What is the question, and why does it matter?

\section{Contributions}\label{sec:contributions}

\begin{itemize}
  \item Say what is new in Chapter~\ref{ch:results}.
\end{itemize}

\section{Outline}\label{sec:outline}

Chapter~\ref{ch:background} has what is needed to read the rest, and
Chapter~\ref{ch:conclusion} says what is still open.

"""#),
            File(path: "chapters/results.tex", text: #"""
\chapter{Results}\label{ch:results}

Table~\ref{tab:results} has the means of Definition~\ref{def:mean}. More is in
Appendix~\ref{ch:data}.

\begin{table}[ht]
  \centering
  \caption{What the table shows.}\label{tab:results}
  \begin{tabular}{lrr}
    \toprule
    Group & $n$ & Mean \\
    \midrule
    First & 12 & 3.4 \\
    Second & 15 & 2.9 \\
    \bottomrule
  \end{tabular}
\end{table}

\begin{theorem}\label{thm:first}
  State what you prove.
\end{theorem}

\begin{proof}
  And prove it.
\end{proof}

"""#),
            File(path: "refs.bib", text: #"""
@article{knuth1984,
  author  = {Donald E. Knuth},
  title   = {Literate Programming},
  journal = {The Computer Journal},
  year    = {1984},
  volume  = {27},
  number  = {2},
  pages   = {97--111},
  doi     = {10.1093/comjnl/27.2.97},
}

"""#),
        ],
    ]
}
