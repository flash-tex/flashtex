//! The tags of a tagged PDF as a tree, with what of the pages each element
//! holds and where its links go.

use crate::access::pdf::{role, Dict};
use crate::diff::pdfdoc::walk;
use flashtex_pdf::reader::{Obj, PdfFile};
use std::collections::{HashMap, HashSet};

/// The deepest nesting followed.
const DEPTH: usize = 200;

/// An element's place in `Tagged::nodes`.
pub type Id = usize;

#[derive(Clone, Debug, PartialEq)]
pub enum Goal {
    Node(Id),
    /// An address outside the document.
    Web(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kid {
    Node(Id),
    /// A marked content: its page (from 0) and id.
    Mark(usize, i32),
    /// Its element is a link to there.
    Link(Goal),
}

#[derive(Clone, Debug, Default)]
pub struct Node {
    /// Its own name, which LaTeX or a package gave it: `theorem-like`.
    pub name: String,
    /// The standard name that is mapped to: `Sect`.
    pub role: String,
    /// What it replaces for a reader who sees no picture.
    pub alt: Option<String>,
    /// Its attributes and its classes' (`ColSpan`, `TextAlign`, …), and the
    /// classes' names.
    pub attributes: HashMap<String, String>,
    pub classes: Vec<String>,
    pub kids: Vec<Kid>,
    /// What it refers to: a footnote's mark to the footnote.
    pub refs: Vec<Id>,
}

#[derive(Debug, Default)]
pub struct Tagged {
    pub nodes: Vec<Node>,
    pub kids: Vec<Kid>,
}

/// A PDF's text string.
pub fn text(b: &[u8]) -> String {
    match b {
        [0xfe, 0xff, rest @ ..] => {
            let units = rest.as_chunks::<2>().0;
            char::decode_utf16(units.iter().map(|c| u16::from_be_bytes(*c)))
                .map(|c| c.unwrap_or('\u{fffd}'))
                .collect()
        }
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => b.iter().map(|c| *c as char).collect(),
    }
}

/// None: the document has no tags.
pub fn read(file: &PdfFile) -> Option<Tagged> {
    let cat = file.catalog().ok()?;
    let root = file.get(cat, "StructTreeRoot")?.as_dict()?;
    let mut nums = Vec::new();
    let _ = walk(file, cat.get("Pages")?, &mut nums, 0);
    let mut r = Reader {
        file,
        pages: nums.iter().enumerate().map(|(i, p)| (p.0, i)).collect(),
        roles: file.get(root, "RoleMap").and_then(Obj::as_dict),
        classes: file.get(root, "ClassMap").and_then(Obj::as_dict),
        ids: HashMap::new(),
        held: HashSet::new(),
        links: Vec::new(),
        refs: Vec::new(),
        nodes: Vec::new(),
    };
    let mut kids = Vec::new();
    r.kids(root.get("K")?, None, 0, &mut kids);
    let Reader {
        ids,
        links,
        refs,
        mut nodes,
        ..
    } = r;
    // (what a link goes to may come after it)
    for (at, num) in links {
        if let Some(to) = ids.get(&num) {
            nodes[at].kids.push(Kid::Link(Goal::Node(*to)));
        }
    }
    for (at, num) in refs {
        nodes[at].refs.extend(ids.get(&num));
    }
    Some(Tagged { nodes, kids })
}

struct Reader<'a> {
    file: &'a PdfFile,
    pages: HashMap<u32, usize>,
    roles: Option<&'a Dict>,
    classes: Option<&'a Dict>,
    /// The elements by their object's number.
    ids: HashMap<u32, Id>,
    /// The marked contents an element holds already: LaTeX's tags give some
    /// to others too (see `access::pdf::repeats`).
    held: HashSet<(usize, i32)>,
    links: Vec<(Id, u32)>,
    refs: Vec<(Id, u32)>,
    nodes: Vec<Node>,
}

impl Reader<'_> {
    fn page(&self, d: &Dict) -> Option<usize> {
        match d.get("Pg") {
            Some(Obj::Ref(n, _)) => self.pages.get(n).copied(),
            _ => None,
        }
    }

    fn kids(&mut self, k: &Obj, page: Option<usize>, depth: usize, out: &mut Vec<Kid>) {
        if depth > DEPTH {
            return;
        }
        let num = match k {
            Obj::Ref(n, _) => Some(*n),
            _ => None,
        };
        if num.is_some_and(|n| self.ids.contains_key(&n)) {
            return;
        }
        let file = self.file;
        let id = |o: &Obj| o.as_number().and_then(|n| n.parse().ok());
        match file.resolve(k) {
            n @ Obj::Number(_) => {
                if let (Some(p), Some(n)) = (page, id(n)) {
                    self.mark(p, n, out);
                }
            }
            Obj::Array(a) => {
                for k in a {
                    self.kids(k, page, depth + 1, out);
                }
            }
            Obj::Dict(d) if d.contains_key("S") => {
                let at = self.nodes.len();
                self.nodes.push(Node::default());
                if let Some(n) = num {
                    self.ids.insert(n, at);
                }
                let node = self.element(d, page, depth, at);
                self.nodes[at] = node;
                out.push(Kid::Node(at));
            }
            Obj::Dict(d) => {
                let page = self.page(d).or(page);
                if let (Some(p), Some(n)) = (page, file.get(d, "MCID").and_then(id)) {
                    self.mark(p, n, out);
                }
            }
            _ => {}
        }
    }

    fn mark(&mut self, page: usize, id: i32, out: &mut Vec<Kid>) {
        if self.held.insert((page, id)) {
            out.push(Kid::Mark(page, id));
        }
    }

    fn element(&mut self, d: &Dict, page: Option<usize>, depth: usize, at: Id) -> Node {
        let file = self.file;
        let page = self.page(d).or(page);
        let mut node = Node {
            name: (file.get(d, "S").and_then(Obj::as_name))
                .unwrap_or("")
                .into(),
            role: role(file, self.roles, d),
            alt: match file.get(d, "Alt") {
                Some(Obj::String(s)) => Some(text(s)),
                _ => None,
            },
            ..Node::default()
        };
        if let Some(c) = file.get(d, "C") {
            for c in listed(c) {
                let Some(name) = file.resolve(c).as_name() else {
                    continue;
                };
                node.classes.push(name.into());
                if let Some(a) = self.classes.and_then(|m| file.get(m, name)) {
                    self.attributes(a, &mut node.attributes);
                }
            }
        }
        if let Some(a) = file.get(d, "A") {
            self.attributes(a, &mut node.attributes);
        }
        for r in file.get(d, "Ref").into_iter().flat_map(listed) {
            if let Obj::Ref(n, _) = r {
                self.refs.push((at, *n));
            }
        }
        if let Some(k) = d.get("K") {
            self.kids(k, page, depth + 1, &mut node.kids);
            for k in listed(file.resolve(k)) {
                let k = file.resolve(k).as_dict();
                let to = k.and_then(|k| file.get(k, "Obj")).and_then(Obj::as_dict);
                if let Some(goal) = to.and_then(|to| self.goal(to, at)) {
                    node.kids.push(Kid::Link(goal));
                }
            }
        }
        node
    }

    fn attributes(&self, a: &Obj, out: &mut HashMap<String, String>) {
        for a in listed(a) {
            let Some(a) = self.file.resolve(a).as_dict() else {
                continue;
            };
            for (k, v) in a {
                let v = match self.file.resolve(v) {
                    Obj::Name(n) | Obj::Number(n) => n.clone(),
                    Obj::String(s) => text(s),
                    _ => continue,
                };
                out.insert(k.clone(), v);
            }
        }
    }

    /// Where a link's annotation goes; one inside the document is kept for
    /// when all elements are known.
    fn goal(&mut self, link: &Dict, at: Id) -> Option<Goal> {
        let a = self.file.get(link, "A")?.as_dict()?;
        if let Some(Obj::String(s)) = self.file.get(a, "URI") {
            return Some(Goal::Web(text(s)));
        }
        if let Some(Obj::Ref(n, _)) = listed(self.file.get(a, "SD")?).first() {
            self.links.push((at, *n));
        }
        None
    }
}

/// The members of an array, or the one thing it is.
fn listed(o: &Obj) -> &[Obj] {
    match o {
        Obj::Array(a) => a,
        o => std::slice::from_ref(o),
    }
}

impl Tagged {
    /// Each element in `kids`, and those in them, in order.
    pub fn each(&self, kids: &[Kid], f: &mut impl FnMut(Id)) {
        for k in kids {
            if let Kid::Node(n) = k {
                f(*n);
                self.each(&self.nodes[*n].kids, f);
            }
        }
    }

    /// The marked contents in `kids`, but for those of elements `skip`
    /// says to leave out.
    pub fn marks(&self, kids: &[Kid], skip: &impl Fn(&Node) -> bool, out: &mut Vec<(usize, i32)>) {
        for k in kids {
            match k {
                Kid::Mark(p, m) => out.push((*p, *m)),
                Kid::Node(n) if !skip(&self.nodes[*n]) => {
                    self.marks(&self.nodes[*n].kids, skip, out)
                }
                _ => {}
            }
        }
    }

    /// Where an element's link goes.
    pub fn link(&self, n: Id) -> Option<&Goal> {
        self.nodes[n].kids.iter().find_map(|k| match k {
            Kid::Link(g) => Some(g),
            _ => None,
        })
    }
}
