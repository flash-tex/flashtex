//! The tagged PDF: what LaTeX left out of its tags, and what the tags say.

use crate::diff::pdfdoc::{walk, write_obj, Update};
use crate::diff::pdftext::{Lexer, Tok};
use flashtex_pdf::deflate::zlib_compress;
use flashtex_pdf::reader::{Obj, PdfFile};
use std::collections::{BTreeMap, HashMap, HashSet};

pub type Dict = BTreeMap<String, Obj>;

/// The deepest nesting followed, of tags and of forms.
const DEPTH: usize = 200;

// ------------------------------------------------------------- the pages

/// Something on a page that has no tag and is no plain line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Left {
    Text,
    Picture,
    Drawing,
}

/// A page's content with its untagged lines marked as decoration.
#[derive(Debug, Default)]
pub struct Marked {
    pub content: Vec<u8>,
    pub changed: bool,
    pub left: Vec<Left>,
}

/// A path as it is built: where it starts, and whether it is only lines
/// along the page's edges, and rectangles.
struct Path {
    from: usize,
    straight: bool,
    at: Option<(f64, f64)>,
}

/// PDF/UA wants all that a page shows to be tagged or marked as decoration
/// (an artifact). LaTeX leaves out the lines TeX draws: a table's, the one
/// over the footnotes, a `\hrule`. Those say nothing a reader who cannot
/// see them would miss, so they are marked. Anything else without a tag
/// may be content: it is left as it is, and told of.
pub fn mark(content: &[u8]) -> Marked {
    let mut out = Marked::default();
    let mut done = 0;
    let mut depth = 0usize;
    let mut path: Option<Path> = None;
    let mut args: Vec<Tok> = Vec::new();
    let mut lx = Lexer::new(content);
    let mut start = 0;
    loop {
        if args.is_empty() {
            start = lx.pos;
        }
        let op = match lx.next() {
            None => break,
            Some(Tok::Op(op)) => op,
            Some(t) => {
                if args.len() < 64 {
                    args.push(t);
                }
                continue;
            }
        };
        let n: Vec<f64> = args
            .iter()
            .filter_map(|a| match a {
                Tok::Num(n) => Some(*n),
                _ => None,
            })
            .collect();
        let mut building = |straight: bool, at: Option<(f64, f64)>| {
            let p = path.get_or_insert(Path {
                from: start,
                straight: true,
                at: None,
            });
            p.straight &= straight;
            p.at = at;
        };
        match op.as_str() {
            "BMC" | "BDC" => depth += 1,
            // one that ends nothing: LaTeX's, after a listing. No viewer
            // needs it, and some complain
            "EMC" if depth == 0 => {
                out.content.extend_from_slice(&content[done..start]);
                done = lx.pos;
                out.changed = true;
            }
            "EMC" => depth -= 1,
            "m" => building(n.len() == 2, n.get(..2).map(|p| (p[0], p[1]))),
            "l" => {
                let from = path.as_ref().and_then(|p| p.at);
                let to = n.get(..2).map(|p| (p[0], p[1]));
                let along = matches!((from, to), (Some(a), Some(b))
                    if (a.0 - b.0).abs() < 0.01 || (a.1 - b.1).abs() < 0.01);
                let p = path.get_or_insert(Path {
                    from: start,
                    straight: true,
                    at: None,
                });
                p.straight &= along;
                p.at = to;
            }
            "re" => building(true, None),
            "h" => {
                if let Some(p) = &mut path {
                    // (back to where it began: a side that may slant)
                    p.straight = false;
                }
            }
            "c" | "v" | "y" => building(false, None),
            "n" => path = None,
            "S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" => {
                if let (0, Some(p)) = (depth, &path) {
                    if p.straight && !matches!(op.as_str(), "s" | "b" | "b*") {
                        out.content.extend_from_slice(&content[done..p.from]);
                        out.content.extend_from_slice(b"\n/Artifact BMC");
                        out.content.extend_from_slice(&content[p.from..lx.pos]);
                        out.content.extend_from_slice(b"\nEMC");
                        done = lx.pos;
                        out.changed = true;
                    } else {
                        out.left.push(Left::Drawing);
                    }
                }
                path = None;
            }
            "Tj" | "TJ" | "'" | "\"" if depth == 0 && shows(&args) => out.left.push(Left::Text),
            "Do" if depth == 0 => out.left.push(Left::Picture),
            "sh" if depth == 0 => out.left.push(Left::Drawing),
            "BI" => {
                if depth == 0 {
                    out.left.push(Left::Picture);
                }
                lx.skip_inline_image();
            }
            _ => {}
        }
        args.clear();
    }
    out.content.extend_from_slice(&content[done..]);
    out
}

/// The operands of a text operator have a character that is no space.
fn shows(args: &[Tok]) -> bool {
    args.iter().any(|a| match a {
        Tok::Str(s) => s.iter().any(|c| *c != b' '),
        Tok::Arr(a) => shows(a),
        _ => false,
    })
}

/// What marking a document's pages did.
pub struct Pages {
    pub bytes: Vec<u8>,
    /// By page (from 1), each kind once.
    pub left: Vec<(usize, Left)>,
}

/// `bytes` (`file`, parsed) with the lines on its pages marked and its
/// `repeats` mended: an incremental update, which changes nothing the pages
/// show.
pub fn pages(bytes: &[u8], file: &PdfFile) -> Result<Pages, String> {
    let mut nums = Vec::new();
    let root = file.catalog()?.get("Pages").ok_or("no /Pages")?;
    walk(file, root, &mut nums, 0)?;
    let mut up = Update::new(bytes, file)?;
    let (mut changed, mut left) = (false, Vec::new());
    for (i, &(num, gen)) in nums.iter().enumerate() {
        let Some(page) = file.objects.get(&num).and_then(Obj::as_dict) else {
            continue;
        };
        let mut m = mark(&file.page_content(page)?);
        m.left.sort_unstable();
        m.left.dedup();
        left.extend(m.left.into_iter().map(|l| (i + 1, l)));
        if !m.changed {
            continue;
        }
        changed = true;
        let data = zlib_compress(&m.content);
        let stream = up.fresh();
        let dict = format!("<</Filter/FlateDecode/Length {}>>", data.len());
        up.stream(stream, &dict, &data);
        let mut page = page.clone();
        page.insert("Contents".into(), Obj::Ref(stream, 0));
        let mut text = String::new();
        write_obj(&Obj::Dict(page), &mut text);
        up.object((num, gen), &text);
    }
    for (num, d) in repeats(file) {
        changed = true;
        let mut text = String::new();
        write_obj(&Obj::Dict(d), &mut text);
        up.object((num, 0), &text);
    }
    let bytes = if changed {
        up.finish()?
    } else {
        bytes.to_vec()
    };
    Ok(Pages { bytes, left })
}

/// The elements that say they hold text which an element before them holds,
/// without it. LaTeX's tags do that for what was measured and thrown away:
/// each number in an `S` column of siunitx would be read out with the second
/// thing on the page (often the authors).
fn repeats(file: &PdfFile) -> Vec<(u32, Dict)> {
    struct Walk<'a> {
        file: &'a PdfFile,
        elements: HashSet<u32>,
        /// By page and id.
        held: HashSet<(u32, String)>,
        out: Vec<(u32, Dict)>,
    }
    impl Walk<'_> {
        fn mark(&self, k: &Obj, page: Option<u32>) -> Option<(u32, String)> {
            match self.file.resolve(k) {
                Obj::Number(n) => Some((page?, n.clone())),
                Obj::Dict(d) if !d.contains_key("S") => {
                    let id = self.file.get(d, "MCID")?.as_number()?;
                    Some((self.page(d).or(page)?, id.into()))
                }
                _ => None,
            }
        }

        fn page(&self, d: &Dict) -> Option<u32> {
            match d.get("Pg") {
                Some(Obj::Ref(n, _)) => Some(*n),
                _ => None,
            }
        }

        fn element(&mut self, k: &Obj, page: Option<u32>, depth: usize) {
            let Obj::Ref(num, _) = k else { return };
            let Some(d) = self.file.resolve(k).as_dict() else {
                return;
            };
            if depth > DEPTH || !self.elements.insert(*num) {
                return;
            }
            let page = self.page(d).or(page);
            let Some(k) = d.get("K") else { return };
            let all = match self.file.resolve(k) {
                Obj::Array(a) => a.as_slice(),
                _ => std::slice::from_ref(k),
            };
            let mut kept = Vec::new();
            for k in all {
                let own = match self.mark(k, page) {
                    Some(m) => self.held.insert(m),
                    None => {
                        self.element(k, page, depth + 1);
                        true
                    }
                };
                if own {
                    kept.push(k.clone());
                }
            }
            if kept.len() < all.len() {
                let mut d = d.clone();
                match kept.is_empty() {
                    true => d.remove("K"),
                    false => d.insert("K".into(), Obj::Array(kept)),
                };
                self.out.push((*num, d));
            }
        }
    }
    let mut w = Walk {
        file,
        elements: HashSet::new(),
        held: HashSet::new(),
        out: Vec::new(),
    };
    let root = (file.catalog().ok())
        .and_then(|c| file.get(c, "StructTreeRoot"))
        .and_then(Obj::as_dict);
    if let Some(k) = root.and_then(|r| r.get("K")) {
        match file.resolve(k) {
            Obj::Array(a) => a.iter().for_each(|k| w.element(k, None, 0)),
            _ => w.element(k, None, 0),
        }
    }
    w.out
}

// -------------------------------------------------------------- the tags

/// One element of the tag tree, in reading order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Element {
    /// A standard name: `H1`, `Table`, `Figure`.
    pub role: String,
    pub depth: usize,
    /// The first page (from 1) with something of it.
    pub page: Option<usize>,
}

/// The document's tags; none when it has none.
pub fn tree(file: &PdfFile) -> Vec<Element> {
    let mut out = Vec::new();
    let Ok(cat) = file.catalog() else { return out };
    let Some(root) = file.get(cat, "StructTreeRoot").and_then(Obj::as_dict) else {
        return out;
    };
    let mut nums = Vec::new();
    if let Some(p) = cat.get("Pages") {
        let _ = walk(file, p, &mut nums, 0);
    }
    let mut t = Tree {
        file,
        pages: nums.iter().enumerate().map(|(i, p)| (p.0, i + 1)).collect(),
        roles: file.get(root, "RoleMap").and_then(Obj::as_dict),
        seen: HashSet::new(),
        out: &mut out,
    };
    if let Some(k) = root.get("K") {
        t.kids(k, None, 0);
    }
    out
}

struct Tree<'a> {
    file: &'a PdfFile,
    pages: HashMap<u32, usize>,
    roles: Option<&'a Dict>,
    seen: HashSet<u32>,
    out: &'a mut Vec<Element>,
}

impl Tree<'_> {
    fn page(&self, d: &Dict) -> Option<usize> {
        match d.get("Pg") {
            Some(Obj::Ref(n, _)) => self.pages.get(n).copied(),
            _ => None,
        }
    }

    /// The first page of what is in `k`.
    fn kids(&mut self, k: &Obj, page: Option<usize>, depth: usize) -> Option<usize> {
        if depth > DEPTH {
            return None;
        }
        if let Obj::Ref(n, _) = k {
            if !self.seen.insert(*n) {
                return None;
            }
        }
        match self.file.resolve(k) {
            // content of the element's own page
            Obj::Number(_) => page,
            Obj::Array(a) => {
                let mut first = None;
                for k in a {
                    let p = self.kids(k, page, depth);
                    first = first.or(p);
                }
                first
            }
            Obj::Dict(d) if d.contains_key("S") => self.element(d, page, depth),
            Obj::Dict(d) => self.page(d).or(page),
            _ => None,
        }
    }

    fn element(&mut self, d: &Dict, page: Option<usize>, depth: usize) -> Option<usize> {
        let page = self.page(d).or(page);
        let at = self.out.len();
        self.out.push(Element {
            role: match self.role(d) {
                t if t == "Table" && self.is_layout(d) => "LayoutTable".into(),
                role => role,
            },
            depth,
            page: None,
        });
        let first = d.get("K").and_then(|k| self.kids(k, page, depth + 1));
        self.out[at].page = first;
        first
    }

    /// LaTeX's `table/tagging=presentation`: a table that only sets things
    /// side by side.
    fn is_layout(&self, d: &Dict) -> bool {
        let said = |o: &Obj| match self.file.resolve(o) {
            Obj::Name(n) => n.ends_with("presentation"),
            Obj::Dict(a) => ["Role", "role"]
                .iter()
                .any(|k| self.file.get(a, k).and_then(Obj::as_name) == Some("presentation")),
            _ => false,
        };
        ["C", "A"].iter().any(|k| match self.file.get(d, k) {
            Some(Obj::Array(a)) => a.iter().any(said),
            Some(o) => said(o),
            None => false,
        })
    }

    /// The standard name of an element: its own, or what the document maps
    /// it to (PDF 2.0 has a map for each name space).
    fn role(&self, d: &Dict) -> String {
        role(self.file, self.roles, d)
    }
}

/// `Tree::role`, with the document's `/RoleMap`.
pub fn role(file: &PdfFile, roles: Option<&Dict>, d: &Dict) -> String {
    let own = file.get(d, "S").and_then(Obj::as_name).unwrap_or("");
    let mut name = own.to_string();
    let mut maps = roles;
    if let Some(m) = (file.get(d, "NS").and_then(Obj::as_dict))
        .and_then(|ns| file.get(ns, "RoleMapNS").and_then(Obj::as_dict))
    {
        maps = Some(m);
    }
    for _ in 0..16 {
        let to = maps.and_then(|m| file.get(m, &name));
        match to {
            Some(Obj::Name(n)) if *n != name => name = n.clone(),
            // (a name and the name space it is of)
            Some(Obj::Array(a)) => {
                let Some(n) = a.first().and_then(|n| file.resolve(n).as_name()) else {
                    break;
                };
                let next = a
                    .get(1)
                    .and_then(|ns| file.resolve(ns).as_dict())
                    .and_then(|ns| file.get(ns, "RoleMapNS").and_then(Obj::as_dict));
                name = n.to_string();
                match next {
                    Some(m) => maps = Some(m),
                    None => break,
                }
            }
            _ => break,
        }
    }
    name
}

/// A heading's level.
fn level(role: &str) -> Option<u32> {
    role.strip_prefix('H')?.parse().ok().filter(|n| *n > 0)
}

/// Headings that skip a level: the page, the level, and the one before it
/// (0: it is the first).
pub fn skips(tree: &[Element]) -> Vec<(Option<usize>, u32, u32)> {
    let mut out = Vec::new();
    let mut last = 0;
    for e in tree {
        if let Some(n) = level(&e.role) {
            if n > last + 1 {
                out.push((e.page, n, last));
            }
            last = n;
        }
    }
    out
}

/// The pages of the tables none of whose cells is a heading. One row or
/// one column is a way to set lines, not a table.
pub fn bare_tables(tree: &[Element]) -> Vec<Option<usize>> {
    let mut out = Vec::new();
    for (i, t) in tree.iter().enumerate().filter(|(_, t)| t.role == "Table") {
        let of = || tree[i + 1..].iter().take_while(|e| e.depth > t.depth);
        let rows = of().filter(|e| e.role == "TR").count();
        let cells = of().filter(|e| e.role == "TD").count();
        if rows > 1 && cells > rows && !of().any(|e| e.role == "TH") {
            out.push(t.page);
        }
    }
    out
}

// ------------------------------------------------------------- the fonts

/// Fonts whose characters cannot be told: read aloud or copied, their text
/// is lost. Each once, with the file of the figure it is in.
pub fn mute_fonts(file: &PdfFile) -> Result<Vec<(usize, String)>, String> {
    let mut seen = HashSet::new();
    let mut out: Vec<(usize, String)> = Vec::new();
    for (i, page) in file.pages()?.into_iter().enumerate() {
        if let Some(r) = file.page_attr(page, "Resources").and_then(Obj::as_dict) {
            resources(file, r, None, 0, &mut seen, &mut |said| {
                if !out.iter().any(|o| o.1 == said) {
                    out.push((i + 1, said));
                }
            });
        }
    }
    Ok(out)
}

fn resources(
    file: &PdfFile,
    res: &Dict,
    figure: Option<&str>,
    depth: usize,
    seen: &mut HashSet<u32>,
    say: &mut dyn FnMut(String),
) {
    let of = |k| {
        file.get(res, k)
            .and_then(Obj::as_dict)
            .into_iter()
            .flatten()
    };
    for (_, f) in of("Font") {
        if let Some(name) = file.resolve(f).as_dict().and_then(|f| mute(file, f)) {
            say(match figure {
                Some(f) => format!("{f}: the font {name}"),
                None => format!("the font {name}"),
            });
        }
    }
    for (_, x) in of("XObject") {
        if let Obj::Ref(n, _) = x {
            if !seen.insert(*n) {
                continue;
            }
        }
        let Obj::Stream { dict, .. } = file.resolve(x) else {
            continue;
        };
        let name = match file.get(dict, "PTEX.FileName") {
            Some(Obj::String(s)) => Some(String::from_utf8_lossy(s).into_owned()),
            _ => None,
        };
        let name = name.as_deref().map(|n| n.trim_start_matches("./"));
        if let (Some(r), true) = (
            file.get(dict, "Resources").and_then(Obj::as_dict),
            depth < 8,
        ) {
            resources(file, r, name.or(figure), depth + 1, seen, say);
        }
    }
}

/// The font's name, when nothing says which characters its codes are.
fn mute(file: &PdfFile, f: &Dict) -> Option<String> {
    if f.contains_key("ToUnicode") {
        return None;
    }
    let plain = |n: &str| match n.split_once('+') {
        Some((tag, rest)) if tag.len() == 6 => rest.to_string(),
        _ => n.to_string(),
    };
    let name = ["BaseFont", "Name"]
        .iter()
        .find_map(|k| file.get(f, k).and_then(Obj::as_name))
        .map(plain);
    match file.get(f, "Subtype").and_then(Obj::as_name)? {
        // (a font of Adobe's own character collections says it by itself)
        "Type0" => {
            let own = file
                .get(f, "DescendantFonts")
                .and_then(Obj::as_array)
                .and_then(|a| file.resolve(a.first()?).as_dict())?;
            let order = file
                .get(own, "CIDSystemInfo")
                .and_then(Obj::as_dict)
                .and_then(|i| file.get(i, "Ordering"));
            let known = matches!(order, Some(Obj::String(o)) if o != b"Identity");
            (!known).then(|| name.unwrap_or_else(|| "of a picture".into()))
        }
        // a bitmap font of TeX's: its characters have numbers, not names
        "Type3" => {
            let differences = file
                .get(f, "Encoding")
                .and_then(Obj::as_dict)
                .and_then(|e| file.get(e, "Differences"))
                .and_then(Obj::as_array)
                .unwrap_or_default();
            let numbered = differences
                .iter()
                .filter_map(|o| file.resolve(o).as_name())
                .all(|n| {
                    let n = n.strip_prefix(['a', 'A', 'g', 'c']).unwrap_or(n);
                    !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit())
                });
            numbered.then(|| name.unwrap_or_else(|| "of a bitmap (Type 3)".into()))
        }
        // TeX's own symbol fonts, as XeTeX's PDF has them
        "Type1" | "TrueType" => {
            let flags = file
                .get(f, "FontDescriptor")
                .and_then(Obj::as_dict)
                .and_then(|d| file.get(d, "Flags").and_then(Obj::as_usize))?;
            let name = name?;
            let unnamed = !f.contains_key("Encoding") || is_math(&name);
            (flags & 4 != 0 && unnamed).then_some(name)
        }
        _ => None,
    }
}

/// A font of TeX's for formulas, by its name.
pub fn is_math(font: &str) -> bool {
    font.contains("Math")
        || ["CMEX", "CMSY", "CMMI", "MSAM", "MSBM"]
            .iter()
            .any(|m| font.contains(m))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marked(s: &str) -> (String, bool, Vec<Left>) {
        let m = mark(s.as_bytes());
        (String::from_utf8(m.content).unwrap(), m.changed, m.left)
    }

    #[test]
    fn lines_are_marked_and_the_rest_told_of() {
        // pdfTeX's rule, XeTeX's, a box
        let (s, n, left) = marked("q\n1 0 0 1 9 9 cm\n[]0 d 0 J 0.4 w 0 0 m 38 0 l S\nQ\n");
        assert_eq!(
            s,
            "q\n1 0 0 1 9 9 cm\n[]0 d 0 J 0.4 w\n/Artifact BMC 0 0 m 38 0 l S\nEMC\nQ\n"
        );
        assert_eq!((n, left), (true, vec![]));
        let (s, n, _) = marked("1 0 0 rg 0 0 9 2 re f 0 5 9 2 re f");
        assert!(n);
        assert_eq!(s.matches("/Artifact BMC").count(), 2);
        assert_eq!(s.matches("EMC").count(), 2);
        // tagged or marked already
        let own = "/P <</MCID 0>> BDC 0 0 m 1 0 l S (a) Tj EMC /Artifact BMC /Im1 Do EMC";
        assert_eq!(marked(own), (own.into(), false, vec![]));
        // what may be content is not hidden
        for (s, l) in [
            ("0 0 m 9 9 l S", Left::Drawing),
            ("0 0 m 9 0 l 9 9 l h S", Left::Drawing),
            ("0 0 m 9 0 l 0 9 l s", Left::Drawing),
            ("0 0 m 1 1 2 2 3 3 c f", Left::Drawing),
            ("/Sh sh", Left::Drawing),
            ("/Im1 Do", Left::Picture),
            ("BI /W 1 /H 1 ID x EI", Left::Picture),
            ("BT [(a) -20 (b)] TJ ET", Left::Text),
        ] {
            assert_eq!(marked(s), (s.into(), false, vec![l]), "{s}");
        }
        assert_eq!(
            marked("/P BMC EMC EMC Q"),
            ("/P BMC EMC Q".into(), true, vec![])
        );
        // nothing is shown
        for s in ["0 0 9 9 re W n", "BT ( ) Tj [( )] TJ ET", ""] {
            assert_eq!(marked(s), (s.into(), false, vec![]), "{s}");
        }
    }

    #[test]
    fn odd_content_does_not_panic() {
        let s = b"q /P <</MCID 0>> BDC 0 0 m 1 0 l S EMC 0 0 9 9 re f [(a)] TJ BI /W 1 ID x EI Q";
        for i in 0..s.len() {
            mark(&s[..i]);
            for c in [b'(', b'<', b'[', b')', b'%', b' ', 0xff] {
                let mut v = s.to_vec();
                v[i] = c;
                mark(&v);
            }
        }
    }

    fn e(depth: usize, role: &str) -> Element {
        Element {
            role: role.into(),
            depth,
            page: Some(1),
        }
    }

    #[test]
    fn fonts_that_do_not_say_what_they_show() {
        let pdf = |fonts: &str| {
            let s = format!(
                "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n\
                 2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n\
                 3 0 obj<</Type/Page/Parent 2 0 R/Resources<</Font<<{fonts}>>/XObject<</X 4 0 R/Y 4 0 R>>>>>>endobj\n\
                 4 0 obj<</Subtype/Form/PTEX.FileName(./p.pdf)/Resources<</Font<</G <</Subtype/Type3/Encoding<</Differences[1/a1/a22]>>>>>>>>/Length 0>>stream\n\nendstream endobj\n\
                 trailer<</Root 1 0 R/Size 5>>\n%%EOF\n"
            );
            let file = PdfFile::parse(s.as_bytes()).unwrap();
            let mut v: Vec<String> = mute_fonts(&file)
                .unwrap()
                .into_iter()
                .map(|f| f.1)
                .collect();
            assert_eq!(
                v.pop().as_deref(),
                Some("p.pdf: the font of a bitmap (Type 3)")
            );
            v
        };
        for (f, name) in [
            ("/Subtype/Type1/BaseFont/ABCDEF+CMEX10/FontDescriptor<</Flags 6>>", "CMEX10"),
            ("/Subtype/Type1/BaseFont/LMMathSymbols8/Encoding<<>>/FontDescriptor<</Flags 4>>", "LMMathSymbols8"),
            ("/Subtype/Type0/BaseFont/X/DescendantFonts[<</CIDSystemInfo<</Ordering(Identity)>>>>]", "X"),
        ] {
            assert_eq!(pdf(&format!("/F<<{f}>>")), [format!("the font {name}")]);
            assert!(pdf(&format!("/F<<{f}/ToUnicode 9 0 R>>")).is_empty());
        }
        for f in [
            "/Subtype/Type1/BaseFont/Helvetica",
            "/Subtype/TrueType/BaseFont/A/Encoding/WinAnsiEncoding/FontDescriptor<</Flags 4>>",
            "/Subtype/Type1/BaseFont/A/FontDescriptor<</Flags 32>>",
            "/Subtype/Type3/Name/DejaVu/Encoding<</Differences[1/a/b]>>",
            "/Subtype/Type0/BaseFont/X/DescendantFonts[<</CIDSystemInfo<</Ordering(Japan1)>>>>]",
        ] {
            assert!(pdf(&format!("/F<<{f}>>")).is_empty(), "{f}");
        }
    }

    #[test]
    fn headings_and_tables() {
        let t = |r: &[&str]| skips(&r.iter().map(|r| e(0, r)).collect::<Vec<_>>());
        assert_eq!(t(&["H1", "P", "H2", "H3", "H1", "H2", "H2"]), vec![]);
        assert_eq!(t(&["H1", "H3", "H4", "H1"]), vec![(Some(1), 3, 1)]);
        assert_eq!(t(&["H2", "H3"]), vec![(Some(1), 2, 0)]);
        assert_eq!(t(&["H", "Hello", "H0", "HX"]), vec![]);
        let table = |cell: &str| {
            let mut v = vec![e(1, "Table")];
            for i in 0..2 {
                v.push(e(2, "TR"));
                v.push(e(3, if i == 0 { cell } else { "TD" }));
                v.push(e(3, "TD"));
            }
            v.push(e(1, "P"));
            v
        };
        assert_eq!(bare_tables(&table("TD")), vec![Some(1)]);
        assert_eq!(bare_tables(&table("TH")), vec![]);
        // one row; one column
        assert_eq!(bare_tables(&table("TD")[..4]), vec![]);
        let column = [
            e(0, "Table"),
            e(1, "TR"),
            e(2, "TD"),
            e(1, "TR"),
            e(2, "TD"),
        ];
        assert_eq!(bare_tables(&column), vec![]);
        // the next table's heading is not this one's
        let two = [table("TD"), table("TH")].concat();
        assert_eq!(bare_tables(&two), vec![Some(1)]);
    }
}
