//! The tagged paper as HTML that is also XML (an e-book needs that): text
//! as text, formulas and pictures as drawings.

use super::tree::{Goal, Id, Kid, Node, Tagged};
use crate::diff::pdftext::{Letter, Letters};
use crate::preview::escaped;
use crate::preview::svg::Part;
use kurbo::Rect;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

/// How a letter looks, but for its size.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Style {
    bold: bool,
    italic: bool,
    mono: bool,
    caps: bool,
    /// Upright where all around it is slanted: `\emph` in a theorem.
    upright: bool,
    /// How many tenths of the text's size it has, if it is larger.
    size: u8,
    color: [u8; 3],
}

/// What a font's name says of its letters.
fn style_of(font: &str) -> Style {
    let n = font.to_ascii_lowercase();
    let has = |all: &[&str]| all.iter().any(|w| n.contains(w));
    let starts = |all: &[&str]| all.iter().any(|w| n.starts_with(w));
    Style {
        bold: has(&["bold", "black", "heavy", "-medi", "demi"])
            || starts(&["cmb", "sfb", "cmssbx", "sfsx", "cmcscb"]),
        italic: has(&["ital", "obli", "slant"])
            || starts(&["cmti", "cmsl", "cmbxti", "sfti", "sfsl", "sfbi", "cmssi"]),
        mono: has(&["mono", "courier", "typewriter", "consol", "-tt", "teletype"])
            || starts(&["cmtt", "sftt", "cmsltt", "cmitt"]),
        caps: has(&["caps", "smcp"]) || starts(&["cmcsc", "sfcc"]),
        ..Style::default()
    }
}

/// A formula or a picture: which part of the drawings it is, on which page.
pub struct Place {
    pub part: usize,
    pub page: usize,
}

pub struct Paper<'a> {
    pub tagged: &'a Tagged,
    pub letters: &'a Letters,
    pub parts: &'a [Part],
    /// The level lines of each page: a table's.
    pub rules: &'a [Vec<Rect>],
    pub places: &'a HashMap<Id, Vec<Place>>,
    /// The marked contents in a box drawn around the text, and the box.
    pub frames: &'a HashMap<(usize, i32), Id>,
}

/// A heading, for the contents.
#[derive(Debug, PartialEq)]
pub struct Heading {
    pub level: usize,
    pub id: String,
    pub html: String,
}

#[derive(Debug, Default)]
pub struct Made {
    pub html: String,
    pub headings: Vec<Heading>,
    /// The paper has contents of its own.
    pub contents: bool,
    /// The title it sets, as text.
    pub title: Option<String>,
    /// Where in `html` a chapter or a section that is in no other begins.
    pub cuts: Vec<usize>,
}

/// An element a line of text can hold.
fn is_inline(n: &Node) -> bool {
    match n.role.as_str() {
        "Span" | "Link" | "Reference" | "Lbl" | "Em" | "Strong" | "Sub" | "Quote" | "Annot"
        | "Figure" | "Code" => n.name != "verbatim" && n.name != "codeline",
        "Formula" => !is_display(n),
        _ => false,
    }
}

fn is_display(n: &Node) -> bool {
    n.classes.iter().any(|c| c == "display")
        || n.attributes.get("Placement").is_some_and(|p| p == "Block")
}

fn is_note(n: &Node) -> bool {
    matches!(n.name.as_str(), "footnote" | "FENote")
}

/// A place figures and tables are collected in, away from the text.
fn is_shelf(n: &Node) -> bool {
    matches!(n.name.as_str(), "figures" | "tables")
}

pub fn is_label(n: &Node) -> bool {
    n.role == "Lbl"
}

/// A heading's level: 1 for those of a paper's sections or a book's
/// chapters, 0 for a book's part.
fn level(n: &Node) -> Option<usize> {
    if n.name == "part-heading" {
        return Some(0);
    }
    n.role.strip_prefix('H')?.parse().ok().filter(|n| *n > 0)
}

pub fn name(id: Id) -> String {
    format!("s{id}")
}

struct Writer<'a> {
    p: &'a Paper<'a>,
    marks: HashMap<(usize, i32), Vec<&'a Letter>>,
    fonts: Vec<Style>,
    /// The size most of the text has.
    size: f64,
    out: String,
    /// The elements that something links to.
    targets: HashSet<Id>,
    goals: &'a HashMap<Id, Option<Id>>,
    /// Where the last letter ended: page, x, baseline and size.
    pen: Option<(usize, f64, f64, f64)>,
    /// A space is due before the next letter.
    space: bool,
    accent: Option<char>,
    /// Where the last picture ended, in the line of text that is open.
    picture: Option<(usize, f64)>,
    /// The letters' style that is open, and what closes it.
    style: Option<(Style, &'static str)>,
    /// Where on each page many lines end: the columns' right edges.
    edges: Vec<Vec<f64>>,
    /// Where the line began that `pen` is on.
    start: f64,
    /// That line has a gap in it, so it is full however it ended.
    filled: bool,
    /// Lines ended by `\\` are not kept: in a table, a caption, a heading.
    tight: bool,
    centred: bool,
    /// In a box.
    framed: bool,
    /// In a figure: where its text begins, at the left.
    left: Option<f64>,
    /// How far the lines of a program are set in, in ems.
    steps: HashMap<Id, f64>,
    /// All around is bold (a heading), and all is emphasised.
    heading: bool,
    emphasis: bool,
    /// What goes at the start of the next paragraph: a theorem's name.
    ahead: String,
    /// Footnotes, written after the text.
    notes: String,
    /// The figures and tables to put after a block.
    after: HashMap<Id, Vec<Id>>,
    /// In no section, and `out` is all there is.
    outer: bool,
    made: Made,
}

pub fn write(p: &Paper) -> Made {
    let mut within: HashMap<Id, Id> = HashMap::new();
    let mut linked = HashSet::new();
    p.tagged.each(&p.tagged.kids, &mut |n| {
        for k in &p.tagged.nodes[n].kids {
            match k {
                Kid::Node(k) => drop(within.insert(*k, n)),
                Kid::Link(Goal::Node(to)) => drop(linked.insert(*to)),
                _ => {}
            }
        }
    });
    // A link to what is no element of its own here (a list's label) goes to
    // what that is in.
    let mut goals: HashMap<Id, Option<Id>> = linked.iter().map(|to| (*to, Some(*to))).collect();
    loop {
        let made = written(p, &goals);
        let mut found = true;
        for to in goals.values_mut() {
            if let Some(n) = *to {
                if !made.html.contains(&format!(" id=\"{}\"", name(n))) {
                    *to = within.get(&n).copied();
                    found = false;
                }
            }
        }
        if found {
            return made;
        }
    }
}

/// `goals`: where to go for each element linked to; none: nowhere.
fn written(p: &Paper, goals: &HashMap<Id, Option<Id>>) -> Made {
    let mut marks: HashMap<(usize, i32), Vec<&Letter>> = HashMap::new();
    let mut sizes: HashMap<i64, usize> = HashMap::new();
    for (i, page) in p.letters.pages.iter().enumerate() {
        for l in page {
            if let Some(m) = l.mark {
                marks.entry((i, m)).or_default().push(l);
                *sizes.entry((l.em * 10.0).round() as i64).or_default() += 1;
            }
        }
    }
    let size = sizes.iter().max_by_key(|(s, n)| (**n, **s));
    let mut targets: HashSet<Id> = goals.values().flatten().copied().collect();
    p.tagged.each(&p.tagged.kids, &mut |n| {
        targets.extend(&p.tagged.nodes[n].refs);
    });
    let mut w = Writer {
        p,
        marks,
        fonts: p.letters.fonts.iter().map(|f| style_of(f)).collect(),
        size: size.map_or(10.0, |(s, _)| *s as f64 / 10.0),
        out: String::new(),
        targets,
        goals,
        pen: None,
        space: false,
        accent: None,
        picture: None,
        style: None,
        edges: p.letters.pages.iter().map(|l| edges(l)).collect(),
        start: 0.0,
        filled: false,
        tight: false,
        centred: false,
        framed: false,
        left: None,
        steps: HashMap::new(),
        heading: false,
        emphasis: false,
        ahead: String::new(),
        notes: String::new(),
        after: HashMap::new(),
        outer: true,
        made: Made::default(),
    };
    w.shelve();
    w.blocks(&p.tagged.kids, "p");
    // (those of a paper that has nothing else)
    let mut rest: Vec<Id> = w.after.drain().flat_map(|a| a.1).collect();
    rest.sort_unstable();
    for f in rest {
        w.float(f);
    }
    if !w.notes.is_empty() {
        let notes = std::mem::take(&mut w.notes);
        w.made.cuts.push(w.out.len());
        let _ = write!(w.out, "<section class=\"notes\">{notes}</section>");
    }
    w.made.html = w.out;
    w.made
}

impl<'a> Writer<'a> {
    fn node(&self, n: Id) -> &'a Node {
        &self.p.tagged.nodes[n]
    }

    /// ` id="…"` when something links to it.
    fn id(&self, n: Id) -> String {
        match self.targets.contains(&n) {
            true => format!(" id=\"{}\"", name(n)),
            false => String::new(),
        }
    }

    fn letters(&self, kids: &[Kid]) -> Vec<(usize, &'a Letter)> {
        let mut marks = Vec::new();
        self.p.tagged.marks(kids, &|_| false, &mut marks);
        (marks.iter())
            .flat_map(|k| self.marks.get(k).into_iter().flatten().map(|l| (k.0, *l)))
            .collect()
    }

    // ------------------------------------------------ figures and tables

    /// Finds each figure and table its place: after the block that first
    /// speaks of it, else after the last one that begins on its page or
    /// before.
    fn shelve(&mut self) {
        let t = self.p.tagged;
        let (mut floats, mut blocks) = (Vec::new(), Vec::new());
        self.shelves(&t.kids, false, &mut floats, &mut blocks);
        let mut speaks: Vec<HashSet<Id>> = Vec::new();
        let mut pages = Vec::new();
        for &b in &blocks {
            let mut to = HashSet::new();
            t.each(&[Kid::Node(b)], &mut |n| {
                if let Some(Goal::Node(g)) = t.link(n) {
                    to.insert(*g);
                }
            });
            speaks.push(to);
            pages.push(self.page(&t.nodes[b].kids));
        }
        for f in floats {
            let mut own = HashSet::new();
            t.each(&[Kid::Node(f)], &mut |n| {
                own.insert(n);
            });
            let page = self.page(&t.nodes[f].kids);
            let spoken = speaks.iter().position(|to| !to.is_disjoint(&own));
            let before = || {
                let page = page?;
                (pages.iter()).rposition(|p| p.is_some_and(|p| p <= page))
            };
            if let Some(i) = spoken.or_else(before) {
                self.after.entry(blocks[i]).or_default().push(f);
            } else {
                self.after.entry(usize::MAX).or_default().push(f);
            }
        }
    }

    /// The figures and tables, and the blocks of text that are in no other.
    fn shelves(&self, kids: &[Kid], shelf: bool, floats: &mut Vec<Id>, blocks: &mut Vec<Id>) {
        for k in kids {
            let Kid::Node(n) = k else { continue };
            let node = self.node(*n);
            match node.role.as_str() {
                _ if is_shelf(node) => self.shelves(&node.kids, true, floats, blocks),
                _ if shelf => floats.push(*n),
                "Document" | "Sect" | "Art" | "DocumentFragment" if node.name != "theorem-like" => {
                    self.shelves(&node.kids, false, floats, blocks)
                }
                _ if node.name == "part" => self.shelves(&node.kids, false, floats, blocks),
                "Note" | "TOC" => {}
                _ if level(node).is_some() || node.name == "title-block" => {}
                // (the works cited are the end of a paper)
                _ if self.works(*n) => {}
                _ => blocks.push(*n),
            }
        }
    }

    /// A bibliography's list: LaTeX's `list` itself, not one with a name.
    fn works(&self, n: Id) -> bool {
        let mut found = false;
        (self.p.tagged).each(&[Kid::Node(n)], &mut |n| {
            let n = self.node(n);
            found |= n.role == "L" && n.name == "list";
        });
        found
    }

    fn page(&self, kids: &[Kid]) -> Option<usize> {
        let mut marks = Vec::new();
        self.p.tagged.marks(kids, &is_note, &mut marks);
        marks.first().map(|m| m.0)
    }

    fn float(&mut self, n: Id) {
        self.end_line();
        let node = self.node(n);
        let _ = write!(self.out, "<figure{}>", self.id(n));
        let (captions, rest): (Vec<Kid>, Vec<Kid>) = (node.kids.iter().cloned())
            .partition(|k| matches!(k, Kid::Node(c) if self.node(*c).role == "Caption"));
        // (a table's goes above it, as on the page)
        let table = (rest.iter()).any(|k| self.holds(k, "Table"));
        if captions.len() > 1 && self.pairs(&captions, &rest) {
            self.out.push_str("</figure>");
            return;
        }
        let caption = |w: &mut Self| {
            for c in w.sorted(&captions) {
                w.block(&c, "p");
            }
        };
        if table {
            caption(self);
        }
        let left = self
            .letters(&rest)
            .iter()
            .fold(f64::MAX, |x, l| x.min(l.1.x0));
        self.left = Some(left).filter(|_| !table);
        self.blocks(&rest, "div");
        self.left = None;
        if !table {
            caption(self);
        }
        self.out.push_str("</figure>");
    }

    /// Where on its page something is.
    fn area(&self, k: &Kid) -> Option<(usize, Rect)> {
        let mut out: Option<(usize, Rect)> = None;
        let mut covers = |page: usize, r: Rect| match &mut out {
            Some((p, all)) if *p == page => *all = all.union(r),
            Some(_) => {}
            None => out = Some((page, r)),
        };
        for (page, l) in self.letters(std::slice::from_ref(k)) {
            if !l.text.trim().is_empty() {
                covers(page, Rect::new(l.x0, l.base - 0.7 * l.em, l.x1, l.base));
            }
        }
        (self.p.tagged).each(std::slice::from_ref(k), &mut |n| {
            for p in self.p.places.get(&n).into_iter().flatten() {
                if let Some(a) = self.p.parts[p.part].area {
                    covers(p.page, a);
                }
            }
        });
        out
    }

    /// `kids` as they stand on the page: LaTeX's tags have a float's
    /// captions with the last one first.
    fn sorted(&self, kids: &[Kid]) -> Vec<Kid> {
        let mut at: Vec<(usize, Rect, Kid)> = Vec::new();
        for k in kids {
            let (page, a) = self.area(k).unwrap_or_default();
            at.push((page, a, k.clone()));
        }
        at.sort_by(|a, b| (a.0.cmp(&b.0)).then(a.1.y0.total_cmp(&b.1.y0)));
        // (those side by side begin at one height)
        for row in at.chunk_by_mut(|a, b| a.0 == b.0 && b.1.y0 - a.1.y0 < self.size) {
            row.sort_by(|a, b| a.1.x0.total_cmp(&b.1.x0));
        }
        at.into_iter().map(|a| a.2).collect()
    }

    /// Pictures and tables in one float that have a caption each: each with
    /// its own, side by side where there is room. False: there is more to it.
    fn pairs(&mut self, captions: &[Kid], rest: &[Kid]) -> bool {
        let t = self.p.tagged;
        let (mut all, mut inside) = (Vec::new(), HashSet::new());
        t.each(rest, &mut |n| {
            if matches!(self.node(n).role.as_str(), "Figure" | "Table") && !inside.contains(&n) {
                all.push(Kid::Node(n));
                t.each(&self.node(n).kids, &mut |k| {
                    inside.insert(k);
                });
            }
        });
        let own = self.letters(&all).len();
        let blank = |l: &&(usize, &Letter)| l.1.text.trim().is_empty();
        let letters = self.letters(rest);
        if letters.len() - letters.iter().filter(blank).count() > own {
            return false;
        }
        let captions = self.sorted(captions);
        let mut of: Vec<Vec<Kid>> = vec![Vec::new(); captions.len()];
        for k in self.sorted(&all) {
            let Some((page, a)) = self.area(&k) else {
                continue;
            };
            let far = |c: &Kid| match self.area(c) {
                Some((p, c)) if p == page => {
                    let aside = (c.x0 - a.x1).max(a.x0 - c.x1).max(0.0);
                    let off = (c.y0 - a.y1).max(a.y0 - c.y1).max(0.0);
                    10.0 * aside + off + 0.1 * (c.center().x - a.center().x).abs()
                }
                _ => f64::MAX,
            };
            let near = (0..captions.len())
                .min_by(|x, y| far(&captions[*x]).total_cmp(&far(&captions[*y])));
            of[near.unwrap_or(0)].push(k);
        }
        self.out.push_str("<div class=\"row\">");
        for (c, own) in captions.iter().zip(&of) {
            self.out.push_str("<figure>");
            let table = own.iter().any(|k| self.holds(k, "Table"));
            if table {
                self.block(c, "p");
            }
            self.blocks(own, "div");
            if !table {
                self.block(c, "p");
            }
            self.out.push_str("</figure>");
        }
        self.out.push_str("</div>");
        true
    }

    fn holds(&self, k: &Kid, role: &str) -> bool {
        let mut found = false;
        (self.p.tagged).each(std::slice::from_ref(k), &mut |n| {
            found |= self.node(n).role == role
        });
        found
    }

    // ------------------------------------------------------------- blocks

    /// `kids` as blocks; those that are text, in a `tag` of their own.
    fn blocks(&mut self, kids: &[Kid], tag: &str) {
        if self.framed || self.p.frames.is_empty() {
            return self.unframed(kids, tag);
        }
        let of: Vec<HashSet<Id>> = kids.iter().map(|k| self.frames(k)).collect();
        let mut at = 0;
        while at < kids.len() {
            // (a box may go on to the next page, as another one)
            let mut end = at + 1;
            while end < kids.len() && of[end].is_disjoint(&of[end - 1]) == of[at].is_empty() {
                end += 1;
            }
            if of[at].is_empty() {
                self.unframed(&kids[at..end], tag);
            } else {
                self.end_line();
                self.framed = true;
                let from = self.out.len();
                self.unframed(&kids[at..end], tag);
                self.framed = false;
                if self.out.len() > from {
                    self.out.insert_str(from, "<div class=\"box\">");
                    self.out.push_str("</div>");
                }
            }
            at = end;
        }
    }

    /// The boxes all of an element is in; none when some of it is in no box.
    fn frames(&self, k: &Kid) -> HashSet<Id> {
        let mut marks = Vec::new();
        (self.p.tagged).marks(std::slice::from_ref(k), &is_note, &mut marks);
        // (what has no letter is of no matter)
        marks.retain(|m| self.marks.contains_key(m) || self.p.frames.contains_key(m));
        let of: Option<HashSet<Id>> = marks
            .iter()
            .map(|m| self.p.frames.get(m).copied())
            .collect();
        of.unwrap_or_default()
    }

    /// The lines of a program (algorithm2e's), which come as paragraphs of
    /// one line each, set in by how deep they are: how far each is, in ems.
    fn steps(&self, kids: &[Kid]) -> HashMap<Id, f64> {
        /// Where a paragraph of one line begins; none for any other.
        fn line(w: &Writer, k: &Kid) -> Option<(Id, usize, f64, f64)> {
            let Kid::Node(mut n) = k else { return None };
            // (a paragraph's one block of text is the paragraph)
            while let [Kid::Node(k)] = w.node(n).kids[..] {
                n = k;
            }
            let node = w.node(n);
            let align = node.attributes.get("TextAlign").map(String::as_str);
            if node.role != "P" || matches!(align, Some("Center" | "End")) {
                return None;
            }
            let all = w.letters(&node.kids);
            let mut seen = all.iter().filter(|l| !l.1.text.trim().is_empty());
            let (page, first) = seen.next()?;
            (seen.all(|(p, l)| p == page && (l.base - first.base).abs() < 0.5 * first.em))
                .then_some((n, *page, first.x0, first.em))
        }
        let mut out = HashMap::new();
        let lines: Vec<_> = kids.iter().map(|k| line(self, k)).collect();
        for run in lines.chunk_by(|a, b| a.is_some() == b.is_some()) {
            let run: Vec<_> = run.iter().flatten().collect();
            let left = run.iter().fold(f64::MAX, |x, l| x.min(l.2));
            let deep = |l: &&&(Id, usize, f64, f64)| l.2 - left > 0.3 * l.3;
            let set = run.iter().filter(deep).count();
            // (short paragraphs are all set in, or none but the first are)
            if run.len() >= 4 && set > 0 && set < run.len() - 1 {
                out.extend(run.iter().map(|l| (l.0, (l.2 - left) / l.3)));
            }
        }
        out
    }

    fn unframed(&mut self, kids: &[Kid], tag: &str) {
        let steps = match self.left {
            None if tag == "p" || tag == "div" => self.steps(kids),
            _ => HashMap::new(),
        };
        self.steps.extend(steps);
        let mut line: Vec<Kid> = Vec::new();
        for k in kids {
            let inline = match k {
                Kid::Node(n) => is_inline(self.node(*n)) || is_note(self.node(*n)),
                _ => true,
            };
            if inline {
                line.push(k.clone());
                continue;
            }
            self.paragraph(&line, tag);
            line.clear();
            self.block(k, tag);
        }
        self.paragraph(&line, tag);
    }

    /// Text and what goes with it, unless it is nothing.
    fn paragraph(&mut self, kids: &[Kid], tag: &str) {
        self.end_line();
        let ahead = std::mem::take(&mut self.ahead);
        let from = self.out.len();
        self.out.push_str(&ahead);
        if !ahead.is_empty() && !kids.is_empty() {
            self.space = true;
        }
        self.inline(kids);
        self.end_line();
        if self.out[from..].trim().is_empty() || self.out.len() == from + ahead.len() {
            // (its time comes)
            self.out.truncate(from);
            self.ahead = ahead;
            return;
        }
        let text = self.out.split_off(from);
        let text = text.trim();
        let open = tag.split(' ').next().unwrap_or(tag);
        let _ = write!(self.out, "<{tag}>{text}</{open}>");
    }

    /// Ends a line of text: the next begins anew.
    fn end_line(&mut self) {
        self.plain();
        (self.pen, self.space, self.accent) = (None, false, None);
        self.picture = None;
    }

    fn block(&mut self, k: &Kid, tag: &str) {
        let Kid::Node(n) = k else { return };
        let n = *n;
        let node = self.node(n);
        let id = self.id(n);
        if is_shelf(node) {
            return;
        }
        self.end_line();
        match node.role.as_str() {
            _ if node.name == "title-block" => {
                let _ = write!(self.out, "<header{id}>");
                for k in &node.kids {
                    let Kid::Node(c) = k else { continue };
                    let c = self.node(*c);
                    match c.name.as_str() {
                        "title-text" => {
                            self.heading = true;
                            let from = self.out.len();
                            self.blocks(&c.kids, "h1");
                            self.heading = false;
                            let title = self.out[from..].split("<sup").next().unwrap_or("");
                            self.made.title = Some(plain(title))
                                .filter(|t| !t.is_empty() && !title.contains("<svg"));
                        }
                        "title-author" => {
                            self.centred = true;
                            self.blocks(&c.kids, "p class=\"author\"");
                            self.centred = false;
                        }
                        "title-date" => self.blocks(&c.kids, "p class=\"date\""),
                        _ => self.block(k, "p"),
                    }
                }
                self.out.push_str("</header>");
            }
            _ if level(node).is_some() => self.title(n, level(node).unwrap_or(1)),
            // (no element of its own: an e-book has a file for each chapter)
            _ if node.name == "part" => {
                if self.outer {
                    self.made.cuts.push(self.out.len());
                }
                let _ = write!(self.out, "<span{id}></span>");
                self.blocks(&node.kids, tag);
            }
            "P" => {
                let align = match node.attributes.get("TextAlign").map(String::as_str) {
                    Some("Center") => " class=\"center\"",
                    Some("End") => " class=\"end\"",
                    _ => "",
                };
                let centred = std::mem::replace(&mut self.centred, align.contains("center"));
                let base = tag.split(' ').next().unwrap_or("p");
                let mut own = if tag.contains(' ') { "" } else { align }.to_string();
                // (an algorithm's lines are set in as they are on the page)
                let mut deep = self.steps.get(&n).copied();
                if let Some(left) = self.left {
                    let first = self.letters(&node.kids);
                    let first = first.iter().find(|l| !l.1.text.trim().is_empty());
                    deep = first.map(|l| (l.1.x0 - left) / l.1.em);
                }
                if let Some(deep) = deep.filter(|_| own.is_empty()) {
                    own = format!(" class=\"line\" style=\"margin-left:{deep:.1}em\"");
                }
                let tag = format!("{tag}{own}{id}");
                // (only the first piece has the name)
                let bare = format!("{base}{own}");
                let pieces = node.kids.iter().any(
                    |k| matches!(k, Kid::Node(n) if !is_inline(self.node(*n)) && !is_note(self.node(*n))),
                );
                if pieces && !id.is_empty() {
                    let _ = write!(self.out, "<span{id}></span>");
                    self.blocks(&node.kids, &bare);
                } else {
                    self.blocks(&node.kids, &tag);
                }
                self.centred = centred;
            }
            "Sect" if node.name == "theorem-like" => {
                let _ = write!(self.out, "<section class=\"theorem\"{id}>");
                for k in &node.kids {
                    match k {
                        Kid::Node(c) if self.node(*c).role == "Caption" => {
                            let kids = &self.node(*c).kids;
                            let id = self.id(*c);
                            let head = self.aside(|w| w.inline(kids));
                            self.ahead = format!("<span class=\"name\"{id}>{}</span>", head.trim());
                        }
                        k => self.blocks(std::slice::from_ref(k), "p"),
                    }
                }
                self.paragraph(&[], "p");
                let ahead = std::mem::take(&mut self.ahead);
                if !ahead.is_empty() {
                    let _ = write!(self.out, "<p>{ahead}</p>");
                }
                self.out.push_str("</section>");
            }
            "Sect" | "Art" => {
                if self.outer {
                    self.made.cuts.push(self.out.len());
                }
                let outer = std::mem::replace(&mut self.outer, false);
                let _ = write!(self.out, "<section{id}>");
                self.blocks(&node.kids, tag);
                self.out.push_str("</section>");
                self.outer = outer;
            }
            "BlockQuote" => {
                let _ = write!(self.out, "<blockquote{id}>");
                self.blocks(&node.kids, "p");
                self.out.push_str("</blockquote>");
            }
            "Caption" => {
                let _ = write!(self.out, "<figcaption{id}>");
                let (labels, rest): (Vec<Kid>, Vec<Kid>) = (node.kids.iter().cloned())
                    .partition(|k| matches!(k, Kid::Node(c) if is_label(self.node(*c))));
                let label = self.aside(|w| w.inline(&labels));
                if !label.trim().is_empty() {
                    self.ahead = format!("<b>{}</b>", label.trim());
                }
                let tight = std::mem::replace(&mut self.tight, true);
                self.blocks(&rest, "div");
                self.paragraph(&[], "div");
                self.tight = tight;
                self.out.push_str(&std::mem::take(&mut self.ahead));
                self.out.push_str("</figcaption>");
            }
            "L" => self.list(n),
            "TOC" => {
                self.made.contents = true;
                let _ = write!(self.out, "<nav{id}>");
                self.contents(&node.kids);
                self.out.push_str("</nav>");
            }
            "Table" => self.table(n),
            "Formula" => self.formula(n),
            "Code" | "Span" => self.listing(n),
            "Note" => {
                let _ = write!(self.out, "<aside{id}>");
                self.blocks(&node.kids, "p");
                self.out.push_str("</aside>");
            }
            _ => {
                if !id.is_empty() {
                    let _ = write!(self.out, "<span{id}></span>");
                }
                self.blocks(&node.kids, tag);
            }
        }
        self.end_line();
        for f in self.after.remove(&n).unwrap_or_default() {
            self.float(f);
        }
    }

    /// A heading; `<h1>` is the paper's title.
    fn title(&mut self, n: Id, level: usize) {
        let node = self.node(n);
        let notes = std::mem::take(&mut self.notes);
        self.heading = true;
        let html = self.aside(|w| w.inline(&node.kids));
        self.heading = false;
        self.notes = notes + &self.notes;
        let html = html.trim();
        if html.is_empty() {
            return;
        }
        let tag = (level + 1).clamp(2, 6);
        let id = name(n);
        let _ = write!(self.out, "<h{tag} id=\"{id}\">{html}</h{tag}>");
        self.made.headings.push(Heading {
            level,
            id,
            html: unlinked(html),
        });
    }

    fn list(&mut self, n: Id) {
        let node = self.node(n);
        let id = self.id(n);
        let kind = match node.name.as_str() {
            "itemize" => "ul",
            "description" => "dl",
            _ => "ol",
        };
        let _ = write!(self.out, "<{kind}{id}>");
        for k in &node.kids {
            let Kid::Node(item) = k else { continue };
            let (item, id) = (self.node(*item), self.id(*item));
            if item.role != "LI" {
                // (a list in a list)
                self.block(k, "p");
                continue;
            }
            let (labels, rest): (Vec<Kid>, Vec<Kid>) = (item.kids.iter().cloned())
                .partition(|k| matches!(k, Kid::Node(c) if self.node(*c).role == "Lbl"));
            let label = self.aside(|w| {
                for l in &labels {
                    if let Kid::Node(l) = l {
                        w.inline(&w.node(*l).kids);
                    }
                }
            });
            let label = label.trim();
            if kind == "dl" {
                let _ = write!(self.out, "<dt{id}>{label}</dt><dd>");
                self.blocks(&rest, "p");
                self.out.push_str("</dd>");
                continue;
            }
            let _ = write!(self.out, "<li{id}>");
            if !label.is_empty() {
                let _ = write!(self.out, "<span class=\"label\">{label}</span>");
            }
            self.out.push_str("<div>");
            self.blocks(&rest, "p");
            self.out.push_str("</div></li>");
        }
        let _ = write!(self.out, "</{kind}>");
    }

    /// Contents without their dots and page numbers.
    fn contents(&mut self, kids: &[Kid]) {
        self.out.push_str("<ol>");
        let mut open = false;
        for k in kids {
            let Kid::Node(n) = k else { continue };
            let node = self.node(*n);
            if node.role == "TOC" {
                // (inside the entry before it)
                if !open {
                    self.out.push_str("<li>");
                }
                self.contents(&node.kids);
                self.out.push_str("</li>");
                open = false;
                continue;
            }
            if std::mem::replace(&mut open, true) {
                self.out.push_str("</li>");
            }
            self.out.push_str("<li>");
            let mut link = None;
            let t = self.p.tagged;
            t.each(&node.kids, &mut |n| {
                if link.is_none() && t.link(n).is_some() {
                    link = Some(n);
                }
            });
            match (link, node.refs.first()) {
                (Some(l), _) => self.inline(&[Kid::Node(l)]),
                (None, to) => {
                    let text = self.aside(|w| w.inline(&node.kids));
                    let text = text.trim_end_matches(|c: char| c.is_ascii_digit());
                    let text = text.trim_end_matches([' ', '.', '\u{a0}']);
                    let _ = match to {
                        Some(to) => {
                            write!(self.out, "<a href=\"#{}\">{text}</a>", name(*to))
                        }
                        None => write!(self.out, "{text}"),
                    };
                }
            }
            self.end_line();
        }
        if open {
            self.out.push_str("</li>");
        }
        self.out.push_str("</ol>");
    }

    /// Lines as they are, in letters of one width.
    fn listing(&mut self, n: Id) {
        let node = self.node(n);
        let mut lines: Vec<Vec<Kid>> = Vec::new();
        let mut captions = Vec::new();
        for k in &node.kids {
            match k {
                Kid::Node(c) if self.node(*c).role == "Caption" => captions.push(k.clone()),
                Kid::Node(c) => lines.push(self.node(*c).kids.clone()),
                Kid::Mark(..) => lines.push(vec![k.clone()]),
                Kid::Link(_) => {}
            }
        }
        // (a listing's lines may be numbered)
        let numbered = |k: &Kid| matches!(k, Kid::Node(c) if is_label(self.node(*c)));
        let lines: Vec<_> = (lines.iter())
            .map(|l| {
                let (number, line): (Vec<Kid>, Vec<Kid>) = l.iter().cloned().partition(numbered);
                (self.letters(&number), self.letters(&line))
            })
            .collect();
        let seen = |l: &&(usize, &Letter)| !l.1.text.trim().is_empty();
        // (the space around it is no line of it)
        let blank = |l: &(Vec<_>, Vec<_>)| l.0.iter().chain(&l.1).find(seen).is_none();
        let from = lines.iter().position(|l| !blank(l)).unwrap_or(0);
        let to = lines.iter().rposition(|l| !blank(l)).map_or(0, |i| i + 1);
        let lines = &lines[from..to];
        let x0 = (lines.iter())
            .flat_map(|l| l.1.iter().filter(seen))
            .fold(f64::MAX, |x, (_, l)| x.min(l.x0));
        // How far apart the letters are set: most often, one after the other.
        let mut steps: HashMap<i64, usize> = HashMap::new();
        for (_, line) in lines {
            for w in line.windows(2) {
                let step = w[1].1.x0 - w[0].1.x0;
                if step > 0.0 && step < 1.2 * w[0].1.em {
                    *steps.entry((step * 20.0).round() as i64).or_default() += 1;
                }
            }
        }
        let step = steps.iter().max_by_key(|(s, n)| (**n, -**s));
        let step = step.map_or(0.525 * self.size, |s| *s.0 as f64 / 20.0);
        let whole = !captions.is_empty();
        if whole {
            self.out.push_str("<figure class=\"listing\">");
            for c in &captions {
                self.block(c, "p");
            }
        }
        let _ = write!(self.out, "<pre{}>", self.id(n));
        for (i, (number, line)) in lines.iter().enumerate() {
            if i > 0 {
                self.out.push('\n');
            }
            if lines.iter().any(|l| !l.0.is_empty()) {
                let number: String = number.iter().map(|l| l.1.text.as_str()).collect();
                let _ = write!(self.out, "<i>{}</i>", escaped(number.trim()));
            }
            let mut pen: Option<(usize, &Letter)> = None;
            for (page, l) in line.iter().filter(seen) {
                let same = pen.filter(|(p, b)| p == page && (b.base - l.base).abs() < 0.5 * l.em);
                if pen.is_some() && same.is_none() {
                    self.out.push('\n');
                }
                let cells = match same {
                    Some((_, b)) => ((l.x0 - b.x0) / step).round() - 1.0,
                    None => ((l.x0 - x0) / step).round(),
                };
                self.out
                    .push_str(&" ".repeat(cells.clamp(0.0, 200.0) as usize));
                self.out.push_str(&escaped(&l.text));
                pen = Some((*page, l));
            }
        }
        self.out.push_str("</pre>");
        if whole {
            self.out.push_str("</figure>");
        }
    }

    fn table(&mut self, n: Id) {
        let node = self.node(n);
        let mut rows: Vec<Vec<Cell>> = Vec::new();
        self.p.tagged.each(&node.kids, &mut |r| {
            if self.node(r).role != "TR" {
                return;
            }
            let mut at = 0;
            let mut row = Vec::new();
            for k in &self.node(r).kids {
                let Kid::Node(c) = k else { continue };
                let cell = self.node(*c);
                if !matches!(cell.role.as_str(), "TD" | "TH") {
                    continue;
                }
                let span = |k| {
                    (cell.attributes.get(k))
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(1)
                };
                let (wide, high): (usize, usize) = (span("ColSpan"), span("RowSpan"));
                let letters = self.letters(&cell.kids);
                let seen = || letters.iter().filter(|l| !l.1.text.trim().is_empty());
                row.push(Cell {
                    node: *c,
                    at,
                    wide,
                    high,
                    page: letters.first().map(|l| l.0),
                    x0: seen().fold(f64::MAX, |x, l| x.min(l.1.x0)),
                    x1: seen().fold(f64::MIN, |x, l| x.max(l.1.x1)),
                    top: seen().fold(f64::MAX, |y, l| y.min(l.1.base)),
                    base: seen().fold(f64::MIN, |y, l| y.max(l.1.base)),
                });
                at += wide;
            }
            rows.push(row);
        });
        let columns = rows.iter().flatten().map(|c| c.at + c.wide).max();
        let align: Vec<&str> = (0..columns.unwrap_or(0))
            .map(|c| aligned(&rows, c))
            .collect();
        let lines = self.lines(&rows);
        let _ = write!(self.out, "<div class=\"table\"><table{}>", self.id(n));
        for (r, row) in rows.iter().enumerate() {
            self.out.push_str("<tr>");
            for c in row {
                let cell = self.node(c.node);
                let tag = if cell.role == "TH" { "th" } else { "td" };
                let mut classes: Vec<&str> = match c.wide {
                    1 => align[c.at],
                    _ => "c",
                }
                .split(' ')
                .filter(|a| !a.is_empty())
                .collect();
                if r == 0 && lines.contains(&(0, c.at)) {
                    classes.push("over");
                }
                if lines.contains(&(r + c.high, c.at)) {
                    classes.push("under");
                }
                let _ = write!(self.out, "<{tag}");
                if !classes.is_empty() {
                    let _ = write!(self.out, " class=\"{}\"", classes.join(" "));
                }
                for (k, v) in [("colspan", c.wide), ("rowspan", c.high)] {
                    if v > 1 {
                        let _ = write!(self.out, " {k}=\"{v}\"");
                    }
                }
                self.out.push('>');
                let kids = &cell.kids;
                let tight = std::mem::replace(&mut self.tight, true);
                let html = self.aside(|w| w.blocks(kids, "p"));
                self.tight = tight;
                self.out.push_str(bare(&html));
                let _ = write!(self.out, "</{tag}>");
            }
            self.out.push_str("</tr>");
        }
        self.out.push_str("</table></div>");
    }

    /// The table's lines: over which row (the last: under the table), and
    /// at which column.
    fn lines(&self, rows: &[Vec<Cell>]) -> HashSet<(usize, usize)> {
        let mut out = HashSet::new();
        let em = self.size;
        let cells = || rows.iter().flatten().filter(|c| c.x0 < c.x1);
        let left = cells().fold(f64::MAX, |x, c| x.min(c.x0)) - 2.0 * em;
        let right = cells().fold(f64::MIN, |x, c| x.max(c.x1)) + 2.0 * em;
        let seen = |r: usize| rows[r].iter().filter(|c| c.x0 < c.x1);
        let column = |at: usize| {
            let own = rows.iter().flatten().filter(|c| c.x0 < c.x1);
            let own = own.filter(|c| c.at == at && c.wide == 1);
            let (a, b) = own.fold((f64::MAX, f64::MIN), |s, c| (s.0.min(c.x0), s.1.max(c.x1)));
            (a + b) / 2.0
        };
        for i in 0..=rows.len() {
            let above = i.checked_sub(1).and_then(|r| {
                let base = seen(r).fold(f64::MIN, |y, c| y.max(c.base));
                seen(r).next().map(|c| (c.page, base))
            });
            let below = (i < rows.len()).then(|| {
                let top = seen(i).fold(f64::MAX, |y, c| y.min(c.top));
                seen(i).next().map(|c| (c.page, top))
            });
            let below = below.flatten();
            let Some(page) = above.or(below).and_then(|a| a.0) else {
                continue;
            };
            let from = above.map_or_else(|| below.map_or(0.0, |b| b.1 - 1.4 * em), |a| a.1);
            let to = match below {
                Some(b) if b.0 == Some(page) => b.1,
                _ => from + 2.5 * em,
            };
            let of = i.min(rows.len() - 1);
            for c in &rows[of] {
                let x = match c.x0 < c.x1 {
                    true => (c.x0 + c.x1) / 2.0,
                    false => column(c.at),
                };
                let rules = self.p.rules.get(page).into_iter().flatten();
                let mut there =
                    rules.filter(|r| from < r.y0 && r.y1 < to && left < r.x0 && r.x1 < right);
                if there.any(|r| r.x0 <= x && x <= r.x1) {
                    // (named by the row it is over)
                    out.insert((i, c.at));
                }
            }
            // The cells above such a line may be others than those below.
            if i > 0 && i < rows.len() {
                let under: Vec<usize> = (rows[i].iter())
                    .filter(|c| out.contains(&(i, c.at)))
                    .flat_map(|c| c.at..c.at + c.wide)
                    .collect();
                for c in &rows[i - 1] {
                    if (c.at..c.at + c.wide).any(|a| under.contains(&a)) {
                        out.insert((i, c.at));
                    }
                }
            }
        }
        out
    }

    // --------------------------------------------------------------- text

    /// What `write` writes, on its own.
    fn aside(&mut self, write: impl FnOnce(&mut Self)) -> String {
        self.plain();
        let outer = std::mem::replace(&mut self.outer, false);
        let was = std::mem::take(&mut self.out);
        let line = (self.pen.take(), self.space, self.accent.take());
        self.space = false;
        write(self);
        self.plain();
        (self.pen, self.space, self.accent) = line;
        self.outer = outer;
        std::mem::replace(&mut self.out, was)
    }

    /// Closes the letters' style.
    fn plain(&mut self) {
        if let Some((_, close)) = self.style.take() {
            self.out.push_str(close);
        }
    }

    fn inline(&mut self, kids: &[Kid]) {
        for k in kids {
            let n = match k {
                Kid::Mark(page, mark) => {
                    self.text(*page, *mark);
                    continue;
                }
                Kid::Link(_) => continue,
                Kid::Node(n) => *n,
            };
            let node = self.node(n);
            let id = self.id(n);
            if is_note(node) {
                self.note(n);
                continue;
            }
            match (node.role.as_str(), node.name.as_str()) {
                ("Formula", _) => self.formula(n),
                ("Figure", _) => self.figure(n),
                (_, "footnotemark") => {
                    // (its own link has the page's little number in it)
                    let kids = &node.kids;
                    let text = self.aside(|w| w.inline(kids));
                    let text = unlinked(&text);
                    let text = text.replace("<sup>", "").replace("</sup>", "");
                    self.plain();
                    let to = (node.refs.first())
                        .map(|r| format!(" href=\"#{}\" role=\"doc-noteref\"", name(*r)));
                    let (open, close) = match &to {
                        Some(to) => (format!("<a{to}>"), "</a>"),
                        None => (String::new(), ""),
                    };
                    self.space = false;
                    let _ = write!(
                        self.out,
                        "<sup{id} class=\"mark\">{open}{}{close}</sup>",
                        text.trim()
                    );
                    // (what follows it is on the line it is raised from)
                    if let Some((page, l)) = self.letters(kids).last() {
                        let (base, em) = self.pen.map_or((l.base, l.em), |p| (p.2, p.3));
                        self.pen = Some((*page, l.x1, base, em));
                    }
                }
                _ => {
                    let (open, close) = self.tags(n);
                    if open.is_empty() {
                        self.inline(&node.kids);
                        continue;
                    }
                    // (what is before its first letter goes before the tag)
                    self.plain();
                    let first = self.letters(&node.kids);
                    if let Some((page, l)) = first.first() {
                        self.before(*page, l, || word(first.iter().map(|l| l.1)));
                        self.pen = Some((*page, l.x0, l.base, l.em));
                    }
                    let was = self.emphasis;
                    self.emphasis |= node.role == "Em" || node.name == "Em";
                    let from = self.out.len();
                    let space = std::mem::take(&mut self.space);
                    // (that nothing in it takes a space before it for its own)
                    self.out.push(' ');
                    self.inline(&node.kids);
                    self.plain();
                    self.emphasis = was;
                    let text = self.out.split_off(from);
                    let text = &text[1..];
                    if text.is_empty() && !open.contains(" id=") {
                        self.space |= space;
                        continue;
                    }
                    if space && !self.out.is_empty() && !self.out.ends_with([' ', '\n']) {
                        self.out.push(' ');
                    }
                    let _ = write!(self.out, "{open}{text}{close}");
                }
            }
        }
    }

    /// The tags of an element in a line; none for one that is only text.
    fn tags(&self, n: Id) -> (String, &'static str) {
        let node = self.node(n);
        let id = self.id(n);
        let text = |v: &str| node.classes.iter().any(|c| c == v);
        match (node.role.as_str(), node.name.as_str()) {
            ("Link", _) => match self.p.tagged.link(n) {
                Some(Goal::Web(to)) if safe(to) => {
                    (format!("<a{id} href=\"{}\">", escaped(to)), "</a>")
                }
                Some(Goal::Node(to)) => match self.goals.get(to) {
                    Some(Some(to)) => (format!("<a{id} href=\"#{}\">", name(*to)), "</a>"),
                    _ => (format!("<span{id}>"), "</span>"),
                },
                _ => (String::new(), ""),
            },
            ("Em", _) | (_, "Em") => (format!("<em{id}>"), "</em>"),
            ("Strong", _) | (_, "Strong") if !self.heading => {
                (format!("<strong{id}>"), "</strong>")
            }
            (_, "text-fragment") if text("sup") => (format!("<sup{id}>"), "</sup>"),
            (_, "text-fragment") if text("sub") => (format!("<sub{id}>"), "</sub>"),
            ("Lbl", _) if !id.is_empty() || self.heading => {
                (format!("<span class=\"number\"{id}>"), "</span>")
            }
            _ if !id.is_empty() => (format!("<span{id}>"), "</span>"),
            _ => (String::new(), ""),
        }
    }

    fn note(&mut self, n: Id) {
        let node = self.node(n);
        let id = name(n);
        let was = std::mem::take(&mut self.notes);
        let (labels, rest): (Vec<Kid>, Vec<Kid>) = (node.kids.iter().cloned())
            .partition(|k| matches!(k, Kid::Node(c) if self.node(*c).role == "Lbl"));
        let label = self.aside(|w| w.inline(&labels));
        let label = unlinked(&label);
        let label = label.replace("<sup>", "").replace("</sup>", "");
        let label = match node.refs.first() {
            Some(back) => format!(
                "<a href=\"#{}\" role=\"doc-backlink\">{}</a>",
                name(*back),
                label.trim()
            ),
            None => label.trim().to_string(),
        };
        let body = self.aside(|w| w.blocks(&rest, "p"));
        let inner = std::mem::replace(&mut self.notes, was);
        let _ = write!(
            self.notes,
            "<div class=\"note\" id=\"{id}\" role=\"doc-footnote\"><span class=\"label\">{label}</span><div>{body}</div></div>{inner}"
        );
    }

    /// What is between the pen and a letter: nothing, a space, a gap as
    /// `\hfill` leaves, or the end of a line that `\\` ended: the word that
    /// comes next, `wide` points, had room on it.
    fn before(&mut self, page: usize, l: &Letter, wide: impl FnOnce() -> f64) {
        let Some(pen) = self.pen else {
            (self.start, self.filled) = (l.x0, false);
            return;
        };
        let (_, x, base, em) = pen;
        if !apart(pen, page, l) {
            return;
        }
        self.space = true;
        let em = em.max(l.em);
        let down = l.base - base;
        if page != pen.0 || down.abs() < 0.7 * em {
            let far = page == pen.0 && l.x0 - x > 3.0 * em;
            if far && !self.tight && !self.heading {
                self.out.push_str("<span class=\"gap\"></span>");
                self.filled = true;
            }
            return;
        }
        let start = std::mem::replace(&mut self.start, l.x0);
        let filled = std::mem::take(&mut self.filled);
        if self.tight || self.heading || !(0.0..4.0 * em).contains(&down) {
            return;
        }
        let edges = self.edges.get(page).map_or(&[][..], |e| e);
        let Some(edge) = edges.iter().find(|e| **e > x - 1.0) else {
            return;
        };
        let room = match self.centred {
            true => 2.0 * edge - start - x,
            false => edge - x,
        };
        if filled || wide() + 1.2 * em < room {
            self.plain();
            self.out.push_str("<br/>");
            self.space = false;
        }
    }

    fn text(&mut self, page: usize, mark: i32) {
        let Some(letters) = self.marks.get(&(page, mark)) else {
            return;
        };
        let letters = letters.clone();
        for (i, l) in letters.iter().enumerate() {
            if l.text.trim().is_empty() {
                // (one that TeX puts after a line does not move the pen)
                self.space = true;
                continue;
            }
            self.before(page, l, || word(letters[i..].iter().copied()));
            self.pen = Some((page, l.x1, l.base, l.em));
            if let Some(a) = l.accent {
                self.accent = Some(a);
                continue;
            }
            let mut s = self.fonts.get(l.font).copied().unwrap_or_default();
            s.color = l.color;
            s.bold &= !self.heading;
            if !self.heading && !self.tight {
                let size = (l.em / self.size * 10.0).round();
                s.size = if size >= 12.0 {
                    size.min(20.0) as u8
                } else {
                    0
                };
            }
            if self.emphasis {
                s.upright = !s.italic;
                s.italic = false;
            }
            let space = std::mem::take(&mut self.space)
                && !self.out.is_empty()
                && !self.out.ends_with([' ', '\n']);
            if self.style.map(|s| s.0).unwrap_or_default() != s {
                self.plain();
                if space {
                    self.out.push(' ');
                }
                self.style = self.styled(s);
            } else if space {
                self.out.push(' ');
            }
            self.out.push_str(&escaped(&l.text));
            if let Some(a) = self.accent.take() {
                self.out.push(a);
            }
        }
    }

    fn styled(&mut self, s: Style) -> Option<(Style, &'static str)> {
        let grey = s.color[0] == s.color[1] && s.color[1] == s.color[2];
        let mut classes = Vec::new();
        for (is, class) in [
            (s.bold, "b"),
            (s.italic, "i"),
            (s.caps, "sc"),
            (s.upright, "up"),
        ] {
            if is {
                classes.push(class);
            }
        }
        if classes.is_empty() && grey && !s.mono && s.size == 0 {
            return Some((s, ""));
        }
        let (tag, close) = match s.mono {
            true => ("code", "</code>"),
            false => ("span", "</span>"),
        };
        let _ = write!(self.out, "<{tag}");
        if !classes.is_empty() {
            let _ = write!(self.out, " class=\"{}\"", classes.join(" "));
        }
        let mut style = String::new();
        if !grey {
            let [r, g, b] = s.color;
            let _ = write!(style, "--c:#{r:02x}{g:02x}{b:02x};");
        }
        if s.size > 0 {
            let _ = write!(style, "font-size:{}em;", s.size as f64 / 10.0);
        }
        if !style.is_empty() {
            let _ = write!(self.out, " style=\"{}\"", style.trim_end_matches(';'));
        }
        self.out.push('>');
        Some((s, close))
    }

    // ----------------------------------------------------------- drawings

    /// The letter of a line of text that a formula in it goes by: where its
    /// baseline is, and its size.
    fn beside(&self, page: usize, a: Rect) -> Option<(f64, f64)> {
        let mut best: Option<(f64, f64, f64)> = None;
        for l in self.p.letters.pages.get(page)? {
            if l.text.trim().is_empty() || !(a.y0 - 1.0..=a.y1 + 1.0).contains(&l.base) {
                continue;
            }
            // (its own letters are no line of text)
            let off = (l.x0 - a.x1).max(a.x0 - l.x1);
            if off < -0.5 {
                continue;
            }
            if best.is_none_or(|b| off < b.0) {
                best = Some((off, l.base, l.em));
            }
        }
        best.map(|b| (b.1, b.2))
    }

    fn formula(&mut self, n: Id) {
        let node = self.node(n);
        let alt = source(node.alt.as_deref().unwrap_or(""));
        let display = is_display(node);
        let places = self.p.places.get(&n).map_or(&[][..], |p| p);
        let mut marks = Vec::new();
        (self.p.tagged).marks(&node.kids, &is_label, &mut marks);
        let own: Vec<(usize, &Letter)> = (marks.iter())
            .flat_map(|k| self.marks.get(k).into_iter().flatten().map(|l| (k.0, *l)))
            .collect();
        if display {
            self.end_line();
            let _ = write!(self.out, "<div class=\"display\"{}>", self.id(n));
        } else {
            self.plain();
        }
        for (i, p) in places.iter().enumerate() {
            let part = &self.p.parts[p.part];
            let Some(mut area) = part.area.filter(|a| a.width() > 0.0) else {
                continue;
            };
            // (a letter has room at its sides)
            for (page, l) in &own {
                if *page == p.page {
                    area.x0 = area.x0.min(l.x0);
                    area.x1 = area.x1.max(l.x1);
                }
            }
            let (mut base, mut em) = (area.y1, self.size);
            if !display {
                if let Some((b, e)) = self.beside(p.page, area) {
                    (base, em) = (b, e);
                }
            }
            if !display {
                // The space before it, by where it is.
                let near = Letter {
                    mark: None,
                    text: "x".into(),
                    accent: None,
                    x0: area.x0,
                    x1: area.x1,
                    base,
                    em,
                    font: 0,
                    color: [0; 3],
                };
                self.before(p.page, &near, || area.width());
                if std::mem::take(&mut self.space)
                    && !self.out.is_empty()
                    && !self.out.ends_with([' ', '\n'])
                {
                    self.out.push(' ');
                }
                self.pen = Some((p.page, area.x1, base, em));
            }
            let style = format!(
                "width:{:.3}em;height:{:.3}em{}",
                area.width() / em,
                area.height() / em,
                match display {
                    true => String::new(),
                    false => format!(";vertical-align:{:.3}em", (base - area.y1) / em),
                }
            );
            // (told once, however many pieces it has)
            let told = match i {
                0 => format!(" role=\"img\" aria-label=\"{}\"", escaped(&alt)),
                _ => " aria-hidden=\"true\"".into(),
            };
            let class = if display {
                " class=\"d\""
            } else {
                " class=\"m\""
            };
            if display {
                self.out.push_str("<div class=\"wide\">");
            }
            let _ = write!(
                self.out,
                "<svg{class}{told} viewBox=\"{}\" style=\"{style}\">{}</svg>",
                view(area),
                // (as light as the text is dark)
                part.body
                    .replace("fill=\"#000000\"", "fill=\"currentColor\"")
                    .replace("stroke=\"#000000\"", "stroke=\"currentColor\"")
            );
            if display {
                self.out.push_str("</div>");
                self.numbers(node, p.page, area, em);
            }
        }
        if display {
            self.out.push_str("</div>");
            self.end_line();
        }
    }

    /// An equation's numbers, each at its line's height.
    fn numbers(&mut self, node: &Node, page: usize, area: Rect, em: f64) {
        let from = self.out.len();
        for k in &node.kids {
            let Kid::Node(l) = k else { continue };
            if !is_label(self.node(*l)) {
                continue;
            }
            let kids = &self.node(*l).kids;
            let letters = self.letters(kids);
            let Some((_, first)) = letters.iter().find(|l| l.0 == page) else {
                continue;
            };
            let text = self.aside(|w| w.inline(kids));
            let middle = first.base - 0.25 * first.em;
            let _ = write!(
                self.out,
                "<span{} style=\"top:{:.3}em\">{}</span>",
                self.id(*l),
                (middle - area.y0) / em,
                text.trim()
            );
        }
        if self.out.len() > from {
            self.out.insert_str(from, "<div class=\"tags\">");
            self.out.push_str("</div>");
        }
    }

    fn figure(&mut self, n: Id) {
        let node = self.node(n);
        let alt = node.alt.as_deref().unwrap_or("").trim();
        let alt = match alt {
            "Alternative text missing!" => "",
            a => a,
        };
        self.plain();
        for p in self.p.places.get(&n).map_or(&[][..], |p| p) {
            let part = &self.p.parts[p.part];
            let Some(area) = part.area.filter(|a| a.width() > 0.0 && a.height() > 0.0) else {
                continue;
            };
            // (one below the other stay so)
            let over = self.picture.replace((p.page, area.y1));
            if over.is_some_and(|(page, y)| page != p.page || y - 1.0 < area.y0) {
                self.out.push_str("<br/>");
            }
            let label = match alt {
                "" => " role=\"img\"".to_string(),
                a => format!(" role=\"img\" aria-label=\"{}\"", escaped(a)),
            };
            let class = if area.height() < 2.0 * self.size {
                "m"
            } else {
                "picture"
            };
            let _ = write!(
                self.out,
                " <svg class=\"{class}\"{}{label} viewBox=\"{}\" style=\"width:{:.3}em\">{}</svg> ",
                self.id(n),
                view(area),
                area.width() / self.size,
                part.body
            );
            self.pen = Some((p.page, area.x1, area.y1, self.size));
        }
    }
}

/// A cell, and where its letters are.
struct Cell {
    node: Id,
    at: usize,
    wide: usize,
    high: usize,
    page: Option<usize>,
    x0: f64,
    x1: f64,
    top: f64,
    base: f64,
}

/// How wide the word is that the letters begin with.
fn word<'a>(letters: impl Iterator<Item = &'a Letter>) -> f64 {
    let mut out: Option<(f64, f64, f64)> = None;
    for l in letters {
        match out {
            Some((x0, x1, base))
                if l.text.trim().is_empty()
                    || (l.base - base).abs() > 0.7 * l.em
                    || l.x0 - x1 > 0.16 * l.em =>
            {
                return x1 - x0;
            }
            _ => out = Some((out.map_or(l.x0, |o| o.0), l.x1, l.base)),
        }
    }
    out.map_or(0.0, |o| o.1 - o.0)
}

/// Where three lines of a page or more end, from the left; and the
/// farthest end.
fn edges(letters: &[Letter]) -> Vec<f64> {
    // (each line's two ends)
    let mut lines: Vec<(f64, f64)> = Vec::new();
    let mut last: Option<&Letter> = None;
    let seen = |l: &&Letter| l.mark.is_some() && !l.text.trim().is_empty();
    for l in letters.iter().filter(seen) {
        match last.filter(|b| (b.base - l.base).abs() <= 0.7 * b.em.max(l.em)) {
            Some(_) => {
                if let Some(line) = lines.last_mut() {
                    line.1 = l.x1;
                }
            }
            None => lines.push((l.x0, l.x1)),
        }
        last = Some(l);
    }
    lines.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut out: Vec<f64> = Vec::new();
    for near in lines.chunk_by(|a, b| b.1 - a.1 < 0.3) {
        if near.len() > 2 {
            out.push(near[near.len() - 1].1);
        }
    }
    // (a line that sticks out is one TeX could not break; another column's
    // begin after the last end)
    let end = out.last().copied().unwrap_or(f64::MIN);
    out.extend(lines.iter().rfind(|l| l.0 > end).map(|l| l.1));
    out
}

/// How a column's cells stand under each other: at the left (none), the
/// right or the middle.
fn aligned(rows: &[Vec<Cell>], column: usize) -> &'static str {
    let cells: Vec<&Cell> = (rows.iter().flatten())
        .filter(|c| c.at == column && c.wide == 1 && c.x0 < c.x1)
        .collect();
    // (on each page the table may be elsewhere)
    let same = |of: &dyn Fn(&Cell) -> f64| {
        (cells.iter()).all(|c| {
            let first = cells.iter().find(|d| d.page == c.page);
            first.is_some_and(|d| (of(c) - of(d)).abs() < 1.0)
        })
    };
    match () {
        _ if cells.len() < 2 || same(&|c| c.x0) => "",
        _ if same(&|c| c.x1) => "r",
        _ if same(&|c| (c.x0 + c.x1) / 2.0) => "c",
        _ => "",
    }
}

/// Whether a letter is a word's distance from where the last one ended.
fn apart((page, x, base, em): (usize, f64, f64, f64), at: usize, l: &Letter) -> bool {
    let em = em.max(l.em);
    page != at || (l.base - base).abs() > 0.7 * em || l.x0 - x > 0.16 * em || x - l.x0 > em
}

fn view(a: Rect) -> String {
    let mut out = String::new();
    for v in [a.x0, a.y0, a.width(), a.height()] {
        if !out.is_empty() {
            out.push(' ');
        }
        let _ = write!(out, "{:.2}", v);
    }
    out
}

/// A link's address a page may have: no script.
fn safe(to: &str) -> bool {
    match to.split_once(':') {
        Some((s, _)) => ["http", "https", "mailto", "ftp", "doi", "tel"]
            .contains(&s.to_ascii_lowercase().as_str()),
        None => true,
    }
}

/// A formula's source, without LaTeX's words around it.
fn source(alt: &str) -> String {
    let s = alt.trim();
    let s = s.strip_prefix("LaTeX formula starts").unwrap_or(s);
    let s = s.strip_suffix("LaTeX formula ends").unwrap_or(s);
    let s = s
        .replace("\\begin {", "\\begin{")
        .replace("\\end {", "\\end{");
    let s = s.trim();
    let s = s.strip_prefix("\\begin{math}").unwrap_or(s);
    let s = s.strip_suffix("\\end{math}").unwrap_or(s);
    s.trim().to_string()
}

/// Without its links (one in another is none).
fn unlinked(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.find('>').map_or(rest.len(), |e| e + 1);
        if !(rest.starts_with("<a ") || rest.starts_with("</a>")) {
            // (nor names: they are elsewhere)
            let tag = &rest[..end];
            match tag.find(" id=\"") {
                Some(at) => {
                    let to = tag[at + 5..].find('"').map_or(tag.len(), |e| at + 6 + e);
                    out.push_str(&tag[..at]);
                    out.push_str(&tag[to..]);
                }
                None => out.push_str(tag),
            }
        }
        rest = &rest[end..];
    }
    out + rest
}

/// Only its text.
pub fn plain(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        rest = &rest[rest.find('>').map_or(rest.len(), |e| e + 1)..];
    }
    out.push_str(rest);
    let out = (out.replace("&lt;", "<").replace("&gt;", ">"))
        .replace("&quot;", "\"")
        .replace("&amp;", "&");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A cell's one paragraph without its tags.
fn bare(html: &str) -> &str {
    let inside = html.strip_prefix("<p").and_then(|h| {
        let h = &h[h.find('>')? + 1..];
        h.strip_suffix("</p>")
    });
    match inside {
        Some(i) if !i.contains("<p") => i,
        _ => html,
    }
}
