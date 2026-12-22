//! SyncTeX for XeTeX: what synctex.c reads of the engine
//! (`synctex-xetex.h`), for the controller the pdfTeX engine has
//! (`flashtex_engine::synctex`), and the routines changes/synctex-rec.ch
//! declares `external`.
//!
//! synctex-xetex.h's differences from pdfTeX's header: a node's file tag and
//! line share its last word, as `lh` and `rh` (`synchronization_field_size`
//! 1, changes/synctex.ch); the file says `Output:pdf` unless `-no-pdf`
//! (`xdv`); in PDF mode every horizontal and vertical position is 4736287sp
//! (one inch) further, and the X and Y offsets are 0; and the job name keeps
//! its quotes (synctex.c's `XeTeX` branches). XeTeX has no forms.

use flashtex_engine::synctex::Engine;

use crate::generated::consts::{
    box_node_size, int_base, medium_node_size, rule_node_size, synctex_code,
};
use crate::generated::Globals;

/// `synctexoffset`: \synctex's place in `eqtb` (whose array starts at 1).
const SYNCTEX_LOC: usize = (int_base + synctex_code - 1) as usize;

/// `SYNCTEX_CURH`'s and `SYNCTEX_CURV`'s offset in PDF mode.
const PDF_ORIGIN: i32 = 4736287;

impl Engine for Globals {
    const XETEX: bool = true;
    const BOX: i32 = box_node_size;
    const RULE: i32 = rule_node_size;
    const MEDIUM: i32 = medium_node_size;
    fn st_int(&self, p: i32) -> i32 {
        self.mem[p as usize].int()
    }
    fn st_type(&self, p: i32) -> i32 {
        self.mem[p as usize].hh().b0()
    }
    fn st_tag(&self, p: i32, size: i32) -> i32 {
        self.mem[(p + size - 1) as usize].hh().lh()
    }
    fn st_line(&self, p: i32, size: i32) -> i32 {
        self.mem[(p + size - 1) as usize].hh().rh()
    }
    fn synctex_value(&self) -> i32 {
        self.eqtb[SYNCTEX_LOC].int()
    }
    fn set_synctex_value(&mut self, v: i32) {
        self.eqtb[SYNCTEX_LOC].set_int(v);
    }
    fn st_cur_h(&self) -> i32 {
        if self.no_pdf_output {
            self.cur_h
        } else {
            self.cur_h + PDF_ORIGIN
        }
    }
    fn st_cur_v(&self) -> i32 {
        if self.no_pdf_output {
            self.cur_v
        } else {
            self.cur_v + PDF_ORIGIN
        }
    }
    fn st_rule(&self) -> (i32, i32, i32) {
        (self.rule_wd, self.rule_ht, self.rule_dp)
    }
    fn st_total_pages(&self) -> i32 {
        self.total_pages
    }
    fn st_cur_form(&self) -> i32 {
        0
    }
    /// `SYNCTEX_interaction`, above batch mode whatever the mode: TeX
    /// Live's xetex says "SyncTeX written on ..." under
    /// `-interaction=batchmode` too, where pdfTeX's says nothing (measured
    /// with TeX Live 2023's; tests/synctex_batch.rs).
    fn st_interaction(&self) -> i32 {
        1
    }
    fn st_offset_is_pdf(&self) -> bool {
        !self.no_pdf_output
    }
    fn st_output_name(&self) -> &'static str {
        if self.no_pdf_output {
            "xdv"
        } else {
            "pdf"
        }
    }
    fn st_job_name(&self) -> String {
        if self.job_name == 0 {
            return String::new();
        }
        String::from_utf8_lossy(&crate::system::tex_string_utf8(self, self.job_name)).into_owned()
    }
    fn st_log_name(&self) -> String {
        String::from_utf8_lossy(&crate::system::tex_string_utf8(self, self.log_name)).into_owned()
    }
    fn st_full_name(&self) -> Option<String> {
        self.host.full_name_of_file.clone()
    }
    fn st_cur_tag(&self) -> i32 {
        self.cur_input.synctex_tag_field
    }
    fn st_untag(&mut self) {
        let outer = self.input_stack[(self.input_ptr - 1) as usize].synctex_tag_field;
        self.cur_input.synctex_tag_field = outer;
        self.synctex_tag_counter -= 1;
    }
    fn st_resident(&self) -> bool {
        self.host.resident.is_some()
    }
    fn st_printf(&mut self, s: &str) {
        use std::io::Write;
        let mut out = std::io::stdout();
        let _ = out.write_all(s.as_bytes());
        let _ = out.flush();
    }
}

/// The routines changes/synctex-rec.ch declares `external`.
impl Globals {
    pub fn synctex_reset(&mut self) {
        Engine::synctex_reset(self)
    }
    pub fn synctex_init_command(&mut self) {
        Engine::synctex_init_command(self)
    }
    pub fn synctex_start_input(&mut self) {
        Engine::synctex_start_input(self)
    }
    pub fn synctex_terminate(&mut self, log_opened: bool) {
        Engine::synctex_terminate(self, log_opened)
    }
    pub fn synctex_sheet(&mut self, mag: i32) {
        Engine::synctex_sheet(self, mag)
    }
    pub fn synctex_teehs(&mut self) {
        Engine::synctex_teehs(self)
    }
    pub fn synctex_vlist(&mut self, b: i32) {
        Engine::synctex_vlist(self, b)
    }
    pub fn synctex_tsilv(&mut self, b: i32) {
        Engine::synctex_tsilv(self, b)
    }
    pub fn synctex_void_vlist(&mut self, p: i32, b: i32) {
        Engine::synctex_void_vlist(self, p, b)
    }
    pub fn synctex_hlist(&mut self, b: i32) {
        Engine::synctex_hlist(self, b)
    }
    pub fn synctex_tsilh(&mut self, b: i32) {
        Engine::synctex_tsilh(self, b)
    }
    pub fn synctex_void_hlist(&mut self, p: i32, b: i32) {
        Engine::synctex_void_hlist(self, p, b)
    }
    pub fn synctex_math(&mut self, p: i32, b: i32) {
        Engine::synctex_math(self, p, b)
    }
    pub fn synctex_horizontal_rule_or_glue(&mut self, p: i32, b: i32) {
        Engine::synctex_horizontal_rule_or_glue(self, p, b)
    }
    pub fn synctex_kern(&mut self, p: i32, b: i32) {
        Engine::synctex_kern(self, p, b)
    }
    pub fn synctex_current(&mut self) {
        Engine::synctex_current(self)
    }
}
