//! What an included PDF page reads of the graphics state it is drawn in.
//!
//! pdfTeX writes an included page as a Form XObject (pdftoepdf.c), and a
//! PDF form inherits the state where it is drawn: colours, text render
//! mode and text state, pen (spec §4.3). The display list's IMAGE item is
//! drawn from a new page's state, so a page drawn elsewhere is the PDF's
//! only when its content paints with none of what differs there before it
//! sets it. This scans the page's content (and the forms it draws) for
//! that, as [`super::interp::state`] bits; it errs towards reading.

use super::interp::state;

/// What `/Name Do` draws in the page or a form of it.
pub enum XObject {
    /// An image: a stencil mask (`/ImageMask true`) paints with the fill
    /// colour, other images with nothing of the state.
    Image { mask: bool },
    /// A form: its content, and a handle for the names in its resources.
    Form { content: Vec<u8>, resources: usize },
    /// Not found or not readable: may read anything.
    Unknown,
}

/// The [`state`] parts `content` paints with before it sets them. `lookup`
/// resolves an XObject name in the resources `resources` stands for.
pub fn page_reads(
    content: &[u8],
    resources: usize,
    lookup: &mut dyn FnMut(usize, &[u8]) -> XObject,
) -> u16 {
    let mut s = Scan {
        set: 0,
        tr: None,
        stack: Vec::new(),
        reads: 0,
    };
    s.run(content, resources, lookup, 0);
    s.reads
}

struct Scan {
    /// The parts the content has set (since the `q` level began).
    set: u16,
    /// The text render mode, once set.
    tr: Option<i64>,
    stack: Vec<(u16, Option<i64>)>,
    reads: u16,
}

const MAX_DEPTH: u32 = 8;

impl Scan {
    fn read(&mut self, parts: u16) {
        self.reads |= parts & !self.set;
    }

    /// Text shown: the fill or the stroke (with the pen), as the render mode
    /// says; an inherited mode is read (where it differs, that is enough).
    fn show(&mut self) {
        let text = state::TR | state::TC | state::TW | state::TZ | state::TS;
        let paints = match self.tr {
            None => state::FILL,
            Some(0) | Some(4) => state::FILL,
            Some(1) | Some(5) => state::STROKE | state::PEN,
            Some(2) | Some(6) => state::FILL | state::STROKE | state::PEN,
            Some(_) => 0,
        };
        self.read(text | paints);
    }

    fn run(
        &mut self,
        content: &[u8],
        resources: usize,
        lookup: &mut dyn FnMut(usize, &[u8]) -> XObject,
        depth: u32,
    ) {
        let mut lex = Lexer { s: content, i: 0 };
        let mut name: Option<Vec<u8>> = None;
        let mut num: Option<i64> = None;
        while let Some(tok) = lex.next() {
            let op = match tok {
                Tok::Name(n) => {
                    name = Some(n);
                    continue;
                }
                Tok::Num(v) => {
                    num = Some(v);
                    continue;
                }
                Tok::Other => continue,
                Tok::Op(op) => op,
            };
            match op.as_slice() {
                b"q" => self.stack.push((self.set, self.tr)),
                b"Q" => {
                    if let Some((set, tr)) = self.stack.pop() {
                        self.set = set;
                        self.tr = tr;
                    }
                }
                b"g" | b"rg" | b"k" | b"cs" | b"sc" | b"scn" => self.set |= state::FILL,
                b"G" | b"RG" | b"K" | b"CS" | b"SC" | b"SCN" => self.set |= state::STROKE,
                b"w" => self.set |= state::WIDTH,
                b"J" => self.set |= state::CAP,
                b"j" => self.set |= state::JOIN,
                b"M" => self.set |= state::MITER,
                b"d" => self.set |= state::DASH,
                b"Tc" => self.set |= state::TC,
                b"Tw" => self.set |= state::TW,
                b"Tz" => self.set |= state::TZ,
                b"TL" | b"TD" => self.set |= state::TL,
                b"Ts" => self.set |= state::TS,
                b"Tr" => {
                    self.set |= state::TR;
                    self.tr = num;
                }
                b"f" | b"F" | b"f*" => self.read(state::FILL),
                b"S" | b"s" => self.read(state::STROKE | state::PEN),
                b"B" | b"B*" | b"b" | b"b*" => self.read(state::FILL | state::STROKE | state::PEN),
                b"Tj" | b"TJ" => self.show(),
                b"'" => {
                    self.read(state::TL);
                    self.show();
                }
                b"\"" => {
                    self.read(state::TL);
                    self.set |= state::TW | state::TC;
                    self.show();
                }
                b"T*" => self.read(state::TL),
                b"BI" => {
                    // a stencil mask paints with the fill colour
                    self.read(state::FILL);
                    lex.skip_inline_image();
                }
                b"Do" => match name.take() {
                    Some(n) => match lookup(resources, &n) {
                        XObject::Image { mask } => {
                            if mask {
                                self.read(state::FILL);
                            }
                        }
                        XObject::Form {
                            content,
                            resources: r,
                        } if depth < MAX_DEPTH => {
                            // the form inherits this state; what it sets
                            // ends with it (`Do` brackets it in q/Q)
                            let saved = (self.set, self.tr, self.stack.len());
                            self.run(&content, r, lookup, depth + 1);
                            self.stack.truncate(saved.2);
                            (self.set, self.tr) = (saved.0, saved.1);
                        }
                        _ => self.read(state::ALL),
                    },
                    None => self.read(state::ALL),
                },
                // a `gs` may set the pen, which only makes it read less
                _ => {}
            }
            name = None;
            num = None;
        }
    }
}

enum Tok {
    Name(Vec<u8>),
    Num(i64),
    Op(Vec<u8>),
    /// A string, an array or dictionary bracket, or a real number.
    Other,
}

struct Lexer<'a> {
    s: &'a [u8],
    i: usize,
}

fn is_white(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' | b'\0')
}

fn is_delim(c: u8) -> bool {
    matches!(
        c,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

impl Lexer<'_> {
    fn next(&mut self) -> Option<Tok> {
        let s = self.s;
        loop {
            while self.i < s.len() && is_white(s[self.i]) {
                self.i += 1;
            }
            if self.i >= s.len() {
                return None;
            }
            if s[self.i] == b'%' {
                while self.i < s.len() && s[self.i] != b'\n' && s[self.i] != b'\r' {
                    self.i += 1;
                }
                continue;
            }
            break;
        }
        let c = s[self.i];
        match c {
            b'(' => {
                let mut depth = 0usize;
                while self.i < s.len() {
                    match s[self.i] {
                        b'\\' => self.i += 1,
                        b'(' => depth += 1,
                        b')' => {
                            depth -= 1;
                            if depth == 0 {
                                self.i += 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                    self.i += 1;
                }
                Some(Tok::Other)
            }
            b'<' => {
                if s.get(self.i + 1) == Some(&b'<') {
                    self.i += 2;
                } else {
                    while self.i < s.len() && s[self.i] != b'>' {
                        self.i += 1;
                    }
                    self.i += 1;
                }
                Some(Tok::Other)
            }
            b'>' | b'[' | b']' | b'{' | b'}' | b')' => {
                self.i += 1;
                Some(Tok::Other)
            }
            b'/' => {
                let start = self.i + 1;
                self.i = start;
                while self.i < s.len() && !is_white(s[self.i]) && !is_delim(s[self.i]) {
                    self.i += 1;
                }
                Some(Tok::Name(s[start..self.i].to_vec()))
            }
            _ => {
                let start = self.i;
                while self.i < s.len() && !is_white(s[self.i]) && !is_delim(s[self.i]) {
                    self.i += 1;
                }
                if self.i == start {
                    self.i += 1;
                    return Some(Tok::Other);
                }
                let w = &s[start..self.i];
                if w[0].is_ascii_digit() || matches!(w[0], b'+' | b'-' | b'.') {
                    return Some(
                        match std::str::from_utf8(w).ok().and_then(|t| t.parse().ok()) {
                            Some(v) => Tok::Num(v),
                            None => Tok::Other,
                        },
                    );
                }
                match w {
                    b"true" | b"false" | b"null" => Some(Tok::Other),
                    _ => Some(Tok::Op(w.to_vec())),
                }
            }
        }
    }

    /// Past an inline image's `ID` data and its `EI`.
    fn skip_inline_image(&mut self) {
        let s = self.s;
        // the dictionary, up to `ID` and the one white-space byte after it
        while let Some(tok) = self.next() {
            if let Tok::Op(op) = tok {
                if op == b"ID" {
                    break;
                }
            }
        }
        self.i += 1;
        // `EI` with white space (or the end) on both sides
        while self.i + 1 < s.len() {
            if s[self.i] == b'E'
                && s[self.i + 1] == b'I'
                && self.i > 0
                && is_white(s[self.i - 1])
                && s.get(self.i + 2).is_none_or(|&c| is_white(c))
            {
                self.i += 2;
                return;
            }
            self.i += 1;
        }
        self.i = s.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reads(content: &str) -> u16 {
        page_reads(content.as_bytes(), 0, &mut |_, n| match n {
            b"Im" => XObject::Image { mask: false },
            b"Mask" => XObject::Image { mask: true },
            b"Fm" => XObject::Form {
                content: b"0 0 10 10 re f".to_vec(),
                resources: 1,
            },
            b"Sh" => XObject::Form {
                content: b"/S sh".to_vec(),
                resources: 1,
            },
            _ => XObject::Unknown,
        })
    }

    #[test]
    fn a_page_reads_what_it_paints_with_before_setting_it() {
        // pdfTeX's own pages set the colours first
        assert_eq!(reads("0 g 0 G 1 0 0 1 5 5 cm 0 0 10 10 re f"), 0);
        // a page without colour operators fills with the inherited colour
        assert_eq!(reads("0 0 10 10 re f"), state::FILL);
        assert_eq!(reads("0 0 m 10 10 l S"), state::STROKE | state::PEN);
        assert_eq!(
            reads("1 0 0 RG 2 w 0 0 m 10 10 l S"),
            state::PEN & !state::WIDTH
        );
        // what a q/Q level set ends with it
        assert_eq!(reads("q 1 g Q 0 0 10 10 re f"), state::FILL);
        // text: the fill, the render mode and the text state
        assert_eq!(
            reads("BT /F1 10 Tf (a) Tj ET"),
            state::FILL | state::TR | state::TC | state::TW | state::TZ | state::TS
        );
        assert_eq!(
            reads("0 g 0 Tr 0 Tc 0 Tw 100 Tz 0 Ts BT /F1 10 Tf (a) Tj ET"),
            0
        );
        assert_eq!(
            reads("0 g 0 Tr 0 Tc 0 Tw 100 Tz 0 Ts 1 Tr BT (a) Tj ET"),
            state::STROKE | state::PEN
        );
        // strings and comments are not operators
        assert_eq!(
            reads("0 g (f S B) Tj % 0 0 10 10 re S\n"),
            state::TR | state::TC | state::TW | state::TZ | state::TS
        );
    }

    #[test]
    fn xobjects_and_inline_images() {
        assert_eq!(reads("/Im Do"), 0);
        assert_eq!(reads("/Mask Do"), state::FILL);
        assert_eq!(reads("/Sh Do"), 0);
        assert_eq!(reads("/Fm Do"), state::FILL);
        assert_eq!(reads("0 g /Fm Do"), 0);
        assert_eq!(reads("/Other Do"), state::ALL);
        // the image's data is not content
        assert_eq!(
            reads("0 g BI /W 2 /H 1 /BPC 8 /CS /G ID \x00S\x01 EI 0 0 m 1 1 l S"),
            state::STROKE | state::PEN
        );
    }
}
