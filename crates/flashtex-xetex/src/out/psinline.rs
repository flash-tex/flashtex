//! Inline PostScript on the page: spc_dvips.c's `ps:` (`PS:`) and `" `
//! specials, which dvipdfmx interprets itself (`mps_exec_inline`, the
//! interpreter of [`super::mpost`]) with the page's own graphics state:
//! the path, the current point, the line state and the CTM of pdfdraw.c,
//! kept on the stack `pdf:bcontent`, `pdf:btrans` and `x:gsave` push
//! ([`super::page::Stream::dev_stack`]). A `gsave` in one special and its
//! `grestore` in another bracket what is between (rotate.sty's
//! `\rotate`), and a transformation left by one special applies to the
//! text after it until another undoes it (harpoon.sty's scaled arrows).
//!
//! What the code writes is xdvipdfmx's bytes ([`Builder::dpx`]); the same
//! operators make the display list's items, the paths and painting through
//! [`Builder::literal`], the saves, restores and transformations through
//! the stream's own state, as `pdf:btrans` makes them.

use super::mpost::{dev_concat, inverse, Device, Draw, Ps};
use super::page::{fx, Builder, Metrics};
use flashtex_engine::displaylist::fixed::Mat;

/// spc_dvips.c's `ps:` state that lasts across specials and pages:
/// `block_pending`, `pending_x`/`pending_y` and `position_set` (the point
/// `ps::[begin]` fixes for the `ps::` specials up to `ps::[end]`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    pending: i32,
    point: (f64, f64),
    position_set: bool,
}

impl<M: Metrics> Device for Builder<'_, M> {
    fn draw(&mut self) -> &mut Draw {
        &mut self.cur().gs.dev_draw
    }

    fn ctm(&self) -> [f64; 6] {
        self.cur_ref().gs.dev_ctm.to_f64()
    }

    fn put(&mut self, b: &[u8]) {
        self.dpx(b);
        self.literal(b);
    }

    fn gsave(&mut self) {
        self.dpx_gsave();
    }

    fn grestore(&mut self) -> bool {
        self.dpx_grestore()
    }

    fn cm(&mut self, b: &[u8], m: [f64; 6]) {
        self.dpx(b);
        let m = Mat(m.map(fx));
        let s = self.cur();
        s.gs.ctm = m.then(&s.gs.ctm);
        s.gs.dev_ctm = m.then(&s.gs.dev_ctm);
    }

    fn is_font(&mut self, name: &[u8]) -> bool {
        self.doc.fonts.is_font_name(name)
    }

    fn show(&mut self, name: &[u8], size: f64, s: &[u8], x: f64, y: f64) -> Result<f64, String> {
        let unit = super::pdfdev::dvi2pts();
        let font = self.doc.fonts.locate_named(name, (size / unit) as i32);
        let width = self.set_string(font, s, (x / unit) as i32, (y / unit) as i32);
        Ok(width * size)
    }
}

impl<M: Metrics> Builder<'_, M> {
    /// `pdf_dev_current_depth`, less the page's own gsave.
    fn dev_depth(&self) -> usize {
        let s = self.cur_ref();
        s.dev_stack.len() + s.bop_gs as usize
    }

    /// `pdf_dev_grestore`: ` Q`, dvipdfmx's own (its `RESTORE` item
    /// counted as one, the fonts reset); false with nothing saved.
    pub(super) fn dpx_grestore(&mut self) -> bool {
        let s = self.cur();
        let ok = s.dev_restore();
        if ok {
            let at = s.dl.items.len() - 1;
            s.sup.dpx_restores.insert(at);
            self.dpx(b" Q");
            self.dpx_reset_fonts = true;
        }
        ok
    }

    /// `pdf_dev_grestore_to(depth)`: a ` Q` for each state saved above
    /// `depth`, and the fonts reset.
    fn grestore_to(&mut self, depth: usize) {
        while self.dev_depth() > depth && self.dpx_grestore() {}
        self.dpx(b"");
        self.dpx_reset_fonts = true;
    }

    /// The path and current point of dvipdfmx's graphics state carried
    /// through a `pdf_dev_concat` of `m` made by another special
    /// (`x:rotate`, `pdf:btrans`, `pdf:bcontent`).
    pub(super) fn dev_draw_concat(&mut self, m: [f64; 6]) {
        if (m[0] * m[3] - m[1] * m[2]).abs() >= 2.5e-16 {
            self.cur().gs.dev_draw.transform(&inverse(&m));
        }
    }

    /// `mps_exec_inline(code, x, y)`, with the document's operand stack.
    fn mps_exec(&mut self, code: &[u8], x: f64, y: f64) -> Result<(), String> {
        let mut stack = std::mem::take(&mut self.doc.pst.ps_stack);
        let r = Ps {
            dev: self,
            stack: &mut stack,
        }
        .exec(code, x, y);
        self.doc.pst.ps_stack = stack;
        r
    }

    /// `mps_include_page` for a MetaPost picture with text: a form, made
    /// as `pdf:bxobj` makes one, about the current point.
    pub(super) fn mps_form(&mut self, name: Vec<u8>, data: &[u8]) -> Result<u32, String> {
        let (bbox, body) = super::mpost::picture(data)?;
        let depth = self.streams.len();
        self.begin_form(name.clone(), bbox.map(fx));
        // (its text widens no link's box, and what it writes is the form's,
        // not this special's on the page)
        let tracking = self.doc.tracking.take();
        let written = self.dpx_buf.take();
        let mut stack = Vec::new();
        let r = Ps {
            dev: self,
            stack: &mut stack,
        }
        .run(body);
        self.doc.tracking = tracking;
        self.grestore_to(0);
        self.dpx_buf = written;
        self.dpx_reset_fonts = false;
        if let Err(e) = r {
            self.streams.truncate(depth);
            return Err(format!("Errors occured while interpreting MPS file: {e}"));
        }
        self.end_form(None);
        match self.doc.named.get(&name) {
            Some(super::doc::Named::Form(id)) => Ok(*id),
            _ => Err("a form without a name".into()),
        }
    }

    /// What follows a run that failed or left the stack changed.
    fn mps_report(&mut self, r: &Result<(), String>, st_depth: usize) {
        match r {
            Err(e) => self.doc.diag(format!(
                "{e}\nInterpreting PS code failed!!! Output might be broken!!!"
            )),
            Ok(()) if st_depth != self.doc.pst.ps_stack.len() => self.doc.diag(
                "Stack not empty after execution of inline PostScript code.\n\
                 >> Your macro package makes some assumption on internal behaviour of DVI drivers.\n\
                 >> It may not compatible with dvipdfmx."
                    .into(),
            ),
            Ok(()) => {}
        }
    }

    /// `ps:` (`spc_handler_ps_literal`), `r` after the `ps:` and the
    /// white space after it: the code run at the special's point, or at
    /// the point a `ps::[begin]` fixed for `ps::` specials. A run that
    /// fails closes what it saved.
    pub(super) fn ps_literal(&mut self, r: &[u8]) {
        let (_, cp) = self.dpx_point();
        let b = &mut self.doc.pst.block;
        let (rest, x, y) = if let Some(rest) = r.strip_prefix(b":[begin]") {
            b.pending += 1;
            b.position_set = true;
            b.point = cp;
            (rest, cp.0, cp.1)
        } else if let Some(rest) = r.strip_prefix(b":[end]") {
            if b.pending <= 0 {
                self.doc.diag("No corresponding ::[begin] found.".into());
                return;
            }
            b.pending -= 1;
            b.position_set = false;
            (rest, b.point.0, b.point.1)
        } else if let Some(rest) = r.strip_prefix(b":") {
            let (x, y) = if b.position_set { b.point } else { cp };
            (rest, x, y)
        } else {
            b.position_set = true;
            b.point = cp;
            (r, cp.0, cp.1)
        };
        let code = &rest[super::mpost::skip_white(rest, 0)..];
        if code.is_empty() {
            return;
        }
        let st_depth = self.doc.pst.ps_stack.len();
        let gs_depth = self.dev_depth();
        let r = self.mps_exec(code, x, y);
        self.mps_report(&r, st_depth);
        if r.is_err() {
            self.grestore_to(gs_depth);
        }
    }

    /// `" ` (`spc_handler_ps_default`): the code run in a saved state
    /// whose origin is the special's point, then everything it left open
    /// closed.
    pub(super) fn ps_default(&mut self, code: &[u8]) {
        let (_, (x, y)) = self.dpx_point();
        self.dpx_gsave();
        let st_depth = self.doc.pst.ps_stack.len();
        let gs_depth = self.dev_depth();
        let _ = dev_concat(self, [1.0, 0.0, 0.0, 1.0, x, y]);
        let r = self.mps_exec(code, x, y);
        let _ = dev_concat(self, [1.0, 0.0, 0.0, 1.0, -x, -y]);
        self.mps_report(&r, st_depth);
        self.grestore_to(gs_depth);
        Device::grestore(self);
    }
}
