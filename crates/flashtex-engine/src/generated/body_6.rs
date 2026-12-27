// GENERATED FILE -- DO NOT EDIT.
// Translated WEB procedures and functions.
// Regenerate with the command in tools/web2rust/README.md.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]
#![allow(unused_parens, unused_mut, unused_variables, unused_assignments)]
#![allow(unused_imports, unused_labels, while_true)]
#![allow(dead_code, unreachable_code, unused_comparisons, clippy::all)]

use super::consts::*;
use super::globals::Globals;
use super::types::*;

impl Globals {
    /// If the nucleus of an `op_noad` is a single character, it is to be
    /// centered vertically with respect to the axis, after first being enlarged
    /// (via a character list in the font) if we are in display style.  The normal
    /// convention for placing displayed limits is to put them above and below the
    /// operator in display style.
    /// The italic correction is removed from the character if there is a subscript
    /// and the limits are not being displayed. The `make_op`
    /// routine returns the value that should be used as an offset between
    /// subscript and superscript.
    /// After `make_op` has acted, `subtype(q)` will be `limits` if and only if
    /// the limits have been set above and below the operator. In that case,
    /// `new_hlist(q)` will already contain the desired final box.
    /// @<Declare math...
    // §926
    pub fn make_op(&mut self, mut q: halfword) -> scaled {
        let mut make_op: scaled = 0;
        let mut delta: scaled = 0; // §926
        let mut p: halfword = 0; // §926
        let mut v: halfword = 0; // §926
        let mut x: halfword = 0; // §926
        let mut y: halfword = 0; // §926
        let mut z: halfword = 0; // §926
        let mut c: quarterword = 0; // §926
        let mut i: four_quarters = four_quarters::default(); // §926
        let mut shift_up: scaled = 0; // §926
        let mut shift_down: scaled = 0; // §926
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if ((__av_mem[crate::ix::U((q) as usize)].hh_b1() == normal) && (self.cur_style < text_style)) {
            __av_mem[crate::ix::U((q) as usize)].set_hh_b1(limits);
        }
        if (__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_rh() == math_char) {
            {
                self.fetch((q).wrapping_add(1i32));
                if ((self.cur_style < text_style) && ((self.cur_i.b2() % 4i32) == list_tag)) {
                    {
                        c = self.cur_i.b3();
                        i = (*self.font_info.at::<8000001>(crate::ix::U((((*self.char_base.at::<9001>(crate::ix::U((self.cur_f) as usize)))).wrapping_add(c)) as usize))).qqqq();
                        if (i.b0() > min_quarterword) {
                            {
                                self.cur_c = c;
                                self.cur_i = i;
                                __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_b1(c);
                            }
                        }
                    }
                }
                delta = (*self.font_info.at::<8000001>(crate::ix::U((((*self.italic_base.at::<9001>(crate::ix::U((self.cur_f) as usize)))).wrapping_add((self.cur_i.b2() / 4i32))) as usize))).int();
                x = self.clean_box((q).wrapping_add(1i32), self.cur_style);
                if ((__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].hh_rh() != empty) && (__av_mem[crate::ix::U((q) as usize)].hh_b1() != limits)) {
                    { let __v1051 = (__av_mem[crate::ix::U(((x).wrapping_add(1i32)) as usize)].int()).wrapping_sub(delta); __av_mem[crate::ix::U(((x).wrapping_add(1i32)) as usize)].set_int(__v1051); }
                }
                { let __v1052 = (self.half((__av_mem[crate::ix::U(((x).wrapping_add(3i32)) as usize)].int()).wrapping_sub(__av_mem[crate::ix::U(((x).wrapping_add(2i32)) as usize)].int()))).wrapping_sub((*self.font_info.at::<8000001>(crate::ix::U(((22i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27695i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int()); __av_mem[crate::ix::U(((x).wrapping_add(4i32)) as usize)].set_int(__v1052); }
                __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_rh(sub_box);
                __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_lh(x);
            }
        } else {
            delta = 0i32;
        }
        if (__av_mem[crate::ix::U((q) as usize)].hh_b1() == limits) {
            // §927
            {
                x = self.clean_box((q).wrapping_add(2i32), (((2i32).wrapping_mul((self.cur_style / 4i32))).wrapping_add(4i32)).wrapping_add((self.cur_style % 2i32)));
                y = self.clean_box((q).wrapping_add(1i32), self.cur_style);
                z = self.clean_box((q).wrapping_add(3i32), ((2i32).wrapping_mul((self.cur_style / 4i32))).wrapping_add(5i32));
                v = self.new_null_box();
                __av_mem[crate::ix::U((v) as usize)].set_hh_b0(vlist_node);
                { let __v1053 = __av_mem[crate::ix::U(((y).wrapping_add(1i32)) as usize)].int(); __av_mem[crate::ix::U(((v).wrapping_add(1i32)) as usize)].set_int(__v1053); }
                if (__av_mem[crate::ix::U(((x).wrapping_add(1i32)) as usize)].int() > __av_mem[crate::ix::U(((v).wrapping_add(1i32)) as usize)].int()) {
                    { let __v1054 = __av_mem[crate::ix::U(((x).wrapping_add(1i32)) as usize)].int(); __av_mem[crate::ix::U(((v).wrapping_add(1i32)) as usize)].set_int(__v1054); }
                }
                if (__av_mem[crate::ix::U(((z).wrapping_add(1i32)) as usize)].int() > __av_mem[crate::ix::U(((v).wrapping_add(1i32)) as usize)].int()) {
                    { let __v1055 = __av_mem[crate::ix::U(((z).wrapping_add(1i32)) as usize)].int(); __av_mem[crate::ix::U(((v).wrapping_add(1i32)) as usize)].set_int(__v1055); }
                }
                x = self.rebox(x, __av_mem[crate::ix::U(((v).wrapping_add(1i32)) as usize)].int());
                y = self.rebox(y, __av_mem[crate::ix::U(((v).wrapping_add(1i32)) as usize)].int());
                z = self.rebox(z, __av_mem[crate::ix::U(((v).wrapping_add(1i32)) as usize)].int());
                { let __v1056 = self.half(delta); __av_mem[crate::ix::U(((x).wrapping_add(4i32)) as usize)].set_int(__v1056); }
                { let __v1057 = (__av_mem[crate::ix::U(((x).wrapping_add(4i32)) as usize)].int()).wrapping_neg(); __av_mem[crate::ix::U(((z).wrapping_add(4i32)) as usize)].set_int(__v1057); }
                { let __v1058 = __av_mem[crate::ix::U(((y).wrapping_add(3i32)) as usize)].int(); __av_mem[crate::ix::U(((v).wrapping_add(3i32)) as usize)].set_int(__v1058); }
                { let __v1059 = __av_mem[crate::ix::U(((y).wrapping_add(2i32)) as usize)].int(); __av_mem[crate::ix::U(((v).wrapping_add(2i32)) as usize)].set_int(__v1059); }
                // §928
                if (__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_rh() == empty) {
                    {
                        self.free_node(x, box_node_size);
                        __av_mem[crate::ix::U(((v).wrapping_add(5i32)) as usize)].set_hh_rh(y);
                    }
                } else {
                    {
                        shift_up = ((*self.font_info.at::<8000001>(crate::ix::U(((11i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27696i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int()).wrapping_sub(__av_mem[crate::ix::U(((x).wrapping_add(2i32)) as usize)].int());
                        if (shift_up < (*self.font_info.at::<8000001>(crate::ix::U(((9i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27696i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int()) {
                            shift_up = (*self.font_info.at::<8000001>(crate::ix::U(((9i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27696i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int();
                        }
                        p = self.new_kern(shift_up);
                        __av_mem[crate::ix::U((p) as usize)].set_hh_rh(y);
                        __av_mem[crate::ix::U((x) as usize)].set_hh_rh(p);
                        p = self.new_kern((*self.font_info.at::<8000001>(crate::ix::U(((13i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27696i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int());
                        __av_mem[crate::ix::U((p) as usize)].set_hh_rh(x);
                        __av_mem[crate::ix::U(((v).wrapping_add(5i32)) as usize)].set_hh_rh(p);
                        { let __v1060 = ((((__av_mem[crate::ix::U(((v).wrapping_add(3i32)) as usize)].int()).wrapping_add((*self.font_info.at::<8000001>(crate::ix::U(((13i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27696i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int())).wrapping_add(__av_mem[crate::ix::U(((x).wrapping_add(3i32)) as usize)].int())).wrapping_add(__av_mem[crate::ix::U(((x).wrapping_add(2i32)) as usize)].int())).wrapping_add(shift_up); __av_mem[crate::ix::U(((v).wrapping_add(3i32)) as usize)].set_int(__v1060); }
                    }
                }
                if (__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].hh_rh() == empty) {
                    self.free_node(z, box_node_size);
                } else {
                    {
                        shift_down = ((*self.font_info.at::<8000001>(crate::ix::U(((12i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27696i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int()).wrapping_sub(__av_mem[crate::ix::U(((z).wrapping_add(3i32)) as usize)].int());
                        if (shift_down < (*self.font_info.at::<8000001>(crate::ix::U(((10i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27696i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int()) {
                            shift_down = (*self.font_info.at::<8000001>(crate::ix::U(((10i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27696i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int();
                        }
                        p = self.new_kern(shift_down);
                        __av_mem[crate::ix::U((y) as usize)].set_hh_rh(p);
                        __av_mem[crate::ix::U((p) as usize)].set_hh_rh(z);
                        p = self.new_kern((*self.font_info.at::<8000001>(crate::ix::U(((13i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27696i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int());
                        __av_mem[crate::ix::U((z) as usize)].set_hh_rh(p);
                        { let __v1061 = ((((__av_mem[crate::ix::U(((v).wrapping_add(2i32)) as usize)].int()).wrapping_add((*self.font_info.at::<8000001>(crate::ix::U(((13i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27696i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int())).wrapping_add(__av_mem[crate::ix::U(((z).wrapping_add(3i32)) as usize)].int())).wrapping_add(__av_mem[crate::ix::U(((z).wrapping_add(2i32)) as usize)].int())).wrapping_add(shift_down); __av_mem[crate::ix::U(((v).wrapping_add(2i32)) as usize)].set_int(__v1061); }
                    }
                }
                // §927
                __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_int(v);
            }
        }
        // §926
        make_op = delta;
        make_op
    }

    /// A ligature found in a math formula does not create a `ligature_node`, because
    /// there is no question of hyphenation afterwards; the ligature will simply be
    /// stored in an ordinary `char_node`, after residing in an `ord_noad`.
    /// The `math_type` is converted to `math_text_char` here if we would not want to
    /// apply an italic correction to the current character unless it belongs
    /// to a math font (i.e., a font with `space=0`).
    /// No boundary characters enter into these ligatures.
    /// @<Declare math...
    // §929
    pub fn make_ord(&mut self, mut q: halfword) {
        let mut a: i32 = 0; // §929
        let mut p: halfword = 0; // §929
        let mut r: halfword = 0; // §929
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        // goto labels: restart, exit
        let mut __goto_1: i32 = 0;
        'l_dispatch_1: loop {
            if __goto_1 <= 0 {
                if (__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].hh_rh() == empty) {
                    if (__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_rh() == empty) {
                        if (__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_rh() == math_char) {
                            {
                                p = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                                if (p != null) {
                                    if ((__av_mem[crate::ix::U((p) as usize)].hh_b0() >= ord_noad) && (__av_mem[crate::ix::U((p) as usize)].hh_b0() <= punct_noad)) {
                                        if (__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh() == math_char) {
                                            if (__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_b0() == __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_b0()) {
                                                {
                                                    __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_rh(math_text_char);
                                                    self.fetch((q).wrapping_add(1i32));
                                                    if ((self.cur_i.b2() % 4i32) == lig_tag) {
                                                        {
                                                            a = ((*self.lig_kern_base.at::<9001>(crate::ix::U((self.cur_f) as usize)))).wrapping_add(self.cur_i.b3());
                                                            self.cur_c = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_b1();
                                                            self.cur_i = (*self.font_info.at::<8000001>(crate::ix::U((a) as usize))).qqqq();
                                                            if (self.cur_i.b0() > stop_flag) {
                                                                {
                                                                    a = (((((*self.lig_kern_base.at::<9001>(crate::ix::U((self.cur_f) as usize)))).wrapping_add((256i32).wrapping_mul(self.cur_i.b2()))).wrapping_add(self.cur_i.b3())).wrapping_add(32768i32)).wrapping_sub((256i32).wrapping_mul(128i32));
                                                                    self.cur_i = (*self.font_info.at::<8000001>(crate::ix::U((a) as usize))).qqqq();
                                                                }
                                                            }
                                                            while true {
                                                                {
                                                                    // §930
                                                                    if (self.cur_i.b1() == self.cur_c) {
                                                                        if (self.cur_i.b0() <= stop_flag) {
                                                                            if (self.cur_i.b2() >= kern_flag) {
                                                                                {
                                                                                    p = self.new_kern((*self.font_info.at::<8000001>(crate::ix::U(((((*self.kern_base.at::<9001>(crate::ix::U((self.cur_f) as usize)))).wrapping_add((256i32).wrapping_mul(self.cur_i.b2()))).wrapping_add(self.cur_i.b3())) as usize))).int());
                                                                                    { let __v1062 = __av_mem[crate::ix::U((q) as usize)].hh_rh(); __av_mem[crate::ix::U((p) as usize)].set_hh_rh(__v1062); }
                                                                                    __av_mem[crate::ix::U((q) as usize)].set_hh_rh(p);
                                                                                    { __goto_1 = 1; continue 'l_dispatch_1; }
                                                                                }
                                                                            } else {
                                                                                {
                                                                                    {
                                                                                        if (self.interrupt != 0i32) {
                                                                                            self.pause_for_instructions();
                                                                                        }
                                                                                    }
                                                                                    match self.cur_i.b2() {
                                                                                        1 | 5 => {
                                                                                            { let __v1063 = self.cur_i.b3(); __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_b1(__v1063); }
                                                                                        }
                                                                                        2 | 6 => {
                                                                                            { let __v1064 = self.cur_i.b3(); __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_hh_b1(__v1064); }
                                                                                        }
                                                                                        3 | 7 | 11 => {
                                                                                            {
                                                                                                r = self.new_noad();
                                                                                                { let __v1065 = self.cur_i.b3(); __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].set_hh_b1(__v1065); }
                                                                                                { let __v1066 = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_b0(); __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].set_hh_b0(__v1066); }
                                                                                                __av_mem[crate::ix::U((q) as usize)].set_hh_rh(r);
                                                                                                __av_mem[crate::ix::U((r) as usize)].set_hh_rh(p);
                                                                                                if (self.cur_i.b2() < 11i32) {
                                                                                                    __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].set_hh_rh(math_char);
                                                                                                } else {
                                                                                                    __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].set_hh_rh(math_text_char);
                                                                                                }
                                                                                            }
                                                                                        }
                                                                                        _ => {
                                                                                            {
                                                                                                { let __v1067 = __av_mem[crate::ix::U((p) as usize)].hh_rh(); __av_mem[crate::ix::U((q) as usize)].set_hh_rh(__v1067); }
                                                                                                { let __v1068 = self.cur_i.b3(); __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_b1(__v1068); }
                                                                                                { let __v1069 = __av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)]; __av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)] = __v1069; }
                                                                                                { let __v1070 = __av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)]; __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)] = __v1070; }
                                                                                                self.free_node(p, noad_size);
                                                                                            }
                                                                                        }
                                                                                    }
                                                                                    if (self.cur_i.b2() > 3i32) {
                                                                                        { __goto_1 = 1; continue 'l_dispatch_1; }
                                                                                    }
                                                                                    __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_rh(math_char);
                                                                                    { __goto_1 = 0; continue 'l_dispatch_1; }
                                                                                }
                                                                            }
                                                                        }
                                                                    }
                                                                    // §929
                                                                    if (self.cur_i.b0() >= stop_flag) {
                                                                        { __goto_1 = 1; continue 'l_dispatch_1; }
                                                                    }
                                                                    a = ((a).wrapping_add(self.cur_i.b0())).wrapping_add(1i32);
                                                                    self.cur_i = (*self.font_info.at::<8000001>(crate::ix::U((a) as usize))).qqqq();
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if __goto_1 <= 1 { // exit
            }
            break 'l_dispatch_1;
        }
    }

    /// The purpose of `make_scripts(q,delta)` is to attach the subscript and/or
    /// superscript of noad `q` to the list that starts at `new_hlist(q)`,
    /// given that the subscript and superscript aren't both empty. The superscript
    /// will appear to the right of the subscript by a given distance `delta`.
    /// We set `shift_down` and `shift_up` to the minimum amounts to shift the
    /// baseline of subscripts and superscripts based on the given nucleus.
    /// @<Declare math...
    // §933
    pub fn make_scripts(&mut self, mut q: halfword, mut delta: scaled) {
        let mut p: halfword = 0; // §933
        let mut x: halfword = 0; // §933
        let mut y: halfword = 0; // §933
        let mut z: halfword = 0; // §933
        let mut shift_up: scaled = 0; // §933
        let mut shift_down: scaled = 0; // §933
        let mut clr: scaled = 0; // §933
        let mut t: small_number = 0; // §933
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        p = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int();
        if (p >= self.hi_mem_min) {
            {
                shift_up = 0i32;
                shift_down = 0i32;
            }
        } else {
            {
                z = self.hpack(p, 0i32, additional);
                if (self.cur_style < script_style) {
                    t = script_size;
                } else {
                    t = script_script_size;
                }
                shift_up = (__av_mem[crate::ix::U(((z).wrapping_add(3i32)) as usize)].int()).wrapping_sub((*self.font_info.at::<8000001>(crate::ix::U(((18i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27695i32).wrapping_add(t)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int());
                shift_down = (__av_mem[crate::ix::U(((z).wrapping_add(2i32)) as usize)].int()).wrapping_add((*self.font_info.at::<8000001>(crate::ix::U(((19i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27695i32).wrapping_add(t)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int());
                self.free_node(z, box_node_size);
            }
        }
        if (__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_rh() == empty) {
            // §934
            {
                x = self.clean_box((q).wrapping_add(3i32), ((2i32).wrapping_mul((self.cur_style / 4i32))).wrapping_add(5i32));
                { let __v1071 = (__av_mem[crate::ix::U(((x).wrapping_add(1i32)) as usize)].int()).wrapping_add(__av_eqtb[crate::ix::U(((29915i32) - 1) as usize)].int()); __av_mem[crate::ix::U(((x).wrapping_add(1i32)) as usize)].set_int(__v1071); }
                if (shift_down < (*self.font_info.at::<8000001>(crate::ix::U(((16i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27695i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int()) {
                    shift_down = (*self.font_info.at::<8000001>(crate::ix::U(((16i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27695i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int();
                }
                clr = (__av_mem[crate::ix::U(((x).wrapping_add(3i32)) as usize)].int()).wrapping_sub((((((((*self.font_info.at::<8000001>(crate::ix::U(((5i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27695i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int()).wrapping_mul(4i32)) as i64).abs()) / ((5i32) as i64)) as i32));
                if (shift_down < clr) {
                    shift_down = clr;
                }
                __av_mem[crate::ix::U(((x).wrapping_add(4i32)) as usize)].set_int(shift_down);
            }
        } else {
            // §933
            {
                // §935
                {
                    x = self.clean_box((q).wrapping_add(2i32), (((2i32).wrapping_mul((self.cur_style / 4i32))).wrapping_add(4i32)).wrapping_add((self.cur_style % 2i32)));
                    { let __v1072 = (__av_mem[crate::ix::U(((x).wrapping_add(1i32)) as usize)].int()).wrapping_add(__av_eqtb[crate::ix::U(((29915i32) - 1) as usize)].int()); __av_mem[crate::ix::U(((x).wrapping_add(1i32)) as usize)].set_int(__v1072); }
                    if (((self.cur_style) % 2) != 0) {
                        clr = (*self.font_info.at::<8000001>(crate::ix::U(((15i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27695i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int();
                    } else {
                        if (self.cur_style < text_style) {
                            clr = (*self.font_info.at::<8000001>(crate::ix::U(((13i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27695i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int();
                        } else {
                            clr = (*self.font_info.at::<8000001>(crate::ix::U(((14i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27695i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int();
                        }
                    }
                    if (shift_up < clr) {
                        shift_up = clr;
                    }
                    clr = (__av_mem[crate::ix::U(((x).wrapping_add(2i32)) as usize)].int()).wrapping_add(((((((*self.font_info.at::<8000001>(crate::ix::U(((5i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27695i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int()) as i64).abs()) / ((4i32) as i64)) as i32));
                    if (shift_up < clr) {
                        shift_up = clr;
                    }
                }
                // §933
                if (__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].hh_rh() == empty) {
                    __av_mem[crate::ix::U(((x).wrapping_add(4i32)) as usize)].set_int((shift_up).wrapping_neg());
                } else {
                    // §936
                    {
                        y = self.clean_box((q).wrapping_add(3i32), ((2i32).wrapping_mul((self.cur_style / 4i32))).wrapping_add(5i32));
                        { let __v1073 = (__av_mem[crate::ix::U(((y).wrapping_add(1i32)) as usize)].int()).wrapping_add(__av_eqtb[crate::ix::U(((29915i32) - 1) as usize)].int()); __av_mem[crate::ix::U(((y).wrapping_add(1i32)) as usize)].set_int(__v1073); }
                        if (shift_down < (*self.font_info.at::<8000001>(crate::ix::U(((17i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27695i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int()) {
                            shift_down = (*self.font_info.at::<8000001>(crate::ix::U(((17i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27695i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int();
                        }
                        clr = ((4i32).wrapping_mul((*self.font_info.at::<8000001>(crate::ix::U(((8i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27696i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int())).wrapping_sub(((shift_up).wrapping_sub(__av_mem[crate::ix::U(((x).wrapping_add(2i32)) as usize)].int())).wrapping_sub((__av_mem[crate::ix::U(((y).wrapping_add(3i32)) as usize)].int()).wrapping_sub(shift_down)));
                        if (clr > 0i32) {
                            {
                                shift_down = (shift_down).wrapping_add(clr);
                                clr = ((((((((*self.font_info.at::<8000001>(crate::ix::U(((5i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27695i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int()).wrapping_mul(4i32)) as i64).abs()) / ((5i32) as i64)) as i32)).wrapping_sub((shift_up).wrapping_sub(__av_mem[crate::ix::U(((x).wrapping_add(2i32)) as usize)].int()));
                                if (clr > 0i32) {
                                    {
                                        shift_up = (shift_up).wrapping_add(clr);
                                        shift_down = (shift_down).wrapping_sub(clr);
                                    }
                                }
                            }
                        }
                        __av_mem[crate::ix::U(((x).wrapping_add(4i32)) as usize)].set_int(delta);
                        p = self.new_kern(((shift_up).wrapping_sub(__av_mem[crate::ix::U(((x).wrapping_add(2i32)) as usize)].int())).wrapping_sub((__av_mem[crate::ix::U(((y).wrapping_add(3i32)) as usize)].int()).wrapping_sub(shift_down)));
                        __av_mem[crate::ix::U((x) as usize)].set_hh_rh(p);
                        __av_mem[crate::ix::U((p) as usize)].set_hh_rh(y);
                        x = self.vpackage(x, 0i32, additional, max_dimen);
                        __av_mem[crate::ix::U(((x).wrapping_add(4i32)) as usize)].set_int(shift_down);
                    }
                }
            }
        }
        // §933
        if (__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int() == null) {
            __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_int(x);
        } else {
            {
                p = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int();
                while (__av_mem[crate::ix::U((p) as usize)].hh_rh() != null) {
                    p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                }
                __av_mem[crate::ix::U((p) as usize)].set_hh_rh(x);
            }
        }
    }

    /// The `make_left_right` function constructs a left or right delimiter of
    /// the required size and returns the value `open_noad` or `close_noad`. The
    /// `right_noad` and `left_noad` will both be based on the original `style`,
    /// so they will have consistent sizes.
    /// We use the fact that `right_noad-left_noad=close_noad-open_noad`.
    /// @<Declare math...
    // §939
    pub fn make_left_right(&mut self, mut q: halfword, mut style: small_number, mut max_d: scaled, mut max_h: scaled) -> small_number {
        let mut make_left_right: small_number = 0;
        let mut delta: scaled = 0; // §939
        let mut delta1: scaled = 0; // §939
        let mut delta2: scaled = 0; // §939
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        self.cur_style = style;
        // §880
        {
            if (self.cur_style < script_style) {
                self.cur_size = text_size;
            } else {
                self.cur_size = (16i32).wrapping_mul(((self.cur_style).wrapping_sub(2i32) / 2i32));
            }
            self.cur_mu = self.x_over_n((*self.font_info.at::<8000001>(crate::ix::U(((6i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27695i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int(), 18i32);
        }
        // §939
        delta2 = (max_d).wrapping_add((*self.font_info.at::<8000001>(crate::ix::U(((22i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27695i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int());
        delta1 = ((max_h).wrapping_add(max_d)).wrapping_sub(delta2);
        if (delta2 > delta1) {
            delta1 = delta2;
        }
        delta = ((delta1 / 500i32)).wrapping_mul(__av_eqtb[crate::ix::U(((29295i32) - 1) as usize)].int());
        delta2 = ((delta1).wrapping_add(delta1)).wrapping_sub(__av_eqtb[crate::ix::U(((29913i32) - 1) as usize)].int());
        if (delta < delta2) {
            delta = delta2;
        }
        { let __v1074 = self.var_delimiter((q).wrapping_add(1i32), self.cur_size, delta); __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_int(__v1074); }
        make_left_right = (__av_mem[crate::ix::U((q) as usize)].hh_b0()).wrapping_sub(10i32);
        make_left_right
    }

    /// Here is the overall plan of `mlist_to_hlist`, and the list of its
    /// local variables.
    // §903
    pub fn mlist_to_hlist(&mut self) {
        let mut mlist: halfword = 0; // §903
        let mut penalties: bool = false; // §903
        let mut style: small_number = 0; // §903
        let mut save_style: small_number = 0; // §903
        let mut q: halfword = 0; // §903
        let mut r: halfword = 0; // §903
        let mut r_type: small_number = 0; // §903
        let mut t: small_number = 0; // §903
        let mut p: halfword = 0; // §903
        let mut x: halfword = 0; // §903
        let mut y: halfword = 0; // §903
        let mut z: halfword = 0; // §903
        let mut pen: i32 = 0; // §903
        let mut s: small_number = 0; // §903
        let mut max_h: scaled = 0; // §903
        let mut max_d: scaled = 0; // §903
        let mut delta: scaled = 0; // §903
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        mlist = self.cur_mlist;
        penalties = self.mlist_penalties;
        style = self.cur_style;
        q = mlist;
        r = null;
        r_type = op_noad;
        max_h = 0i32;
        max_d = 0i32;
        // §880
        {
            if (self.cur_style < script_style) {
                self.cur_size = text_size;
            } else {
                self.cur_size = (16i32).wrapping_mul(((self.cur_style).wrapping_sub(2i32) / 2i32));
            }
            self.cur_mu = self.x_over_n((*self.font_info.at::<8000001>(crate::ix::U(((6i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27695i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int(), 18i32);
        }
        // §903
        while (q != null) {
            // §904
            {
                // goto labels: reswitch, L82, L80, L81
                let mut __goto_1: i32 = 0;
                'l_dispatch_1: loop {
                    if __goto_1 <= 0 {
                        // §905
                        delta = 0i32;
                        match __av_mem[crate::ix::U((q) as usize)].hh_b0() {
                            bin_noad => {
                                match r_type {
                                    bin_noad | op_noad | rel_noad | open_noad | punct_noad | left_noad => {
                                        {
                                            __av_mem[crate::ix::U((q) as usize)].set_hh_b0(ord_noad);
                                            { __goto_1 = 0; continue 'l_dispatch_1; }
                                        }
                                    }
                                    _ => {
                                    }
                                }
                            }
                            rel_noad | close_noad | punct_noad | right_noad => {
                                {
                                    // §906
                                    if (r_type == bin_noad) {
                                        __av_mem[crate::ix::U((r) as usize)].set_hh_b0(ord_noad);
                                    }
                                    // §905
                                    if (__av_mem[crate::ix::U((q) as usize)].hh_b0() == right_noad) {
                                        { __goto_1 = 2; continue 'l_dispatch_1; }
                                    }
                                }
                            }
                            left_noad => {
                                // §910
                                { __goto_1 = 2; continue 'l_dispatch_1; }
                            }
                            fraction_noad => {
                                {
                                    self.make_fraction(q);
                                    { __goto_1 = 1; continue 'l_dispatch_1; }
                                }
                            }
                            op_noad => {
                                {
                                    delta = self.make_op(q);
                                    if (__av_mem[crate::ix::U((q) as usize)].hh_b1() == limits) {
                                        { __goto_1 = 1; continue 'l_dispatch_1; }
                                    }
                                }
                            }
                            ord_noad => {
                                self.make_ord(q);
                            }
                            open_noad | inner_noad => {
                            }
                            radical_noad => {
                                self.make_radical(q);
                            }
                            over_noad => {
                                self.make_over(q);
                            }
                            under_noad => {
                                self.make_under(q);
                            }
                            accent_noad => {
                                self.make_math_accent(q);
                            }
                            vcenter_noad => {
                                self.make_vcenter(q);
                            }
                            style_node => {
                                // §907
                                {
                                    self.cur_style = __av_mem[crate::ix::U((q) as usize)].hh_b1();
                                    // §880
                                    {
                                        if (self.cur_style < script_style) {
                                            self.cur_size = text_size;
                                        } else {
                                            self.cur_size = (16i32).wrapping_mul(((self.cur_style).wrapping_sub(2i32) / 2i32));
                                        }
                                        self.cur_mu = self.x_over_n((*self.font_info.at::<8000001>(crate::ix::U(((6i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27695i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int(), 18i32);
                                    }
                                    // §907
                                    { __goto_1 = 3; continue 'l_dispatch_1; }
                                }
                            }
                            choice_node => {
                                // §908
                                {
                                    match (self.cur_style / 2i32) {
                                        0 => {
                                            {
                                                p = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_lh();
                                                __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_lh(null);
                                            }
                                        }
                                        1 => {
                                            {
                                                p = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_rh();
                                                __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_rh(null);
                                            }
                                        }
                                        2 => {
                                            {
                                                p = __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_lh();
                                                __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].set_hh_lh(null);
                                            }
                                        }
                                        3 => {
                                            {
                                                p = __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_rh();
                                                __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].set_hh_rh(null);
                                            }
                                        }
                                        _ => {}
                                    }
                                    self.flush_node_list(__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_lh());
                                    self.flush_node_list(__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_rh());
                                    self.flush_node_list(__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_lh());
                                    self.flush_node_list(__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_rh());
                                    __av_mem[crate::ix::U((q) as usize)].set_hh_b0(style_node);
                                    { let __v1075 = self.cur_style; __av_mem[crate::ix::U((q) as usize)].set_hh_b1(__v1075); }
                                    __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_int(0i32);
                                    __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].set_int(0i32);
                                    if (p != null) {
                                        {
                                            z = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                                            __av_mem[crate::ix::U((q) as usize)].set_hh_rh(p);
                                            while (__av_mem[crate::ix::U((p) as usize)].hh_rh() != null) {
                                                p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                                            }
                                            __av_mem[crate::ix::U((p) as usize)].set_hh_rh(z);
                                        }
                                    }
                                    { __goto_1 = 3; continue 'l_dispatch_1; }
                                }
                            }
                            ins_node | mark_node | adjust_node | whatsit_node | penalty_node | disc_node => {
                                // §907
                                { __goto_1 = 3; continue 'l_dispatch_1; }
                            }
                            rule_node => {
                                {
                                    if (__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int() > max_h) {
                                        max_h = __av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int();
                                    }
                                    if (__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].int() > max_d) {
                                        max_d = __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].int();
                                    }
                                    { __goto_1 = 3; continue 'l_dispatch_1; }
                                }
                            }
                            glue_node => {
                                {
                                    // §909
                                    if (__av_mem[crate::ix::U((q) as usize)].hh_b1() == mu_glue) {
                                        {
                                            x = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_lh();
                                            y = self.math_glue(x, self.cur_mu);
                                            self.delete_glue_ref(x);
                                            __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_lh(y);
                                            __av_mem[crate::ix::U((q) as usize)].set_hh_b1(normal);
                                        }
                                    } else {
                                        if ((self.cur_size != text_size) && (__av_mem[crate::ix::U((q) as usize)].hh_b1() == cond_math_glue)) {
                                            {
                                                p = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                                                if (p != null) {
                                                    if ((__av_mem[crate::ix::U((p) as usize)].hh_b0() == glue_node) || (__av_mem[crate::ix::U((p) as usize)].hh_b0() == kern_node)) {
                                                        {
                                                            { let __v1076 = __av_mem[crate::ix::U((p) as usize)].hh_rh(); __av_mem[crate::ix::U((q) as usize)].set_hh_rh(__v1076); }
                                                            __av_mem[crate::ix::U((p) as usize)].set_hh_rh(null);
                                                            self.flush_node_list(p);
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    // §907
                                    { __goto_1 = 3; continue 'l_dispatch_1; }
                                }
                            }
                            kern_node => {
                                {
                                    self.math_kern(q, self.cur_mu);
                                    { __goto_1 = 3; continue 'l_dispatch_1; }
                                }
                            }
                            _ => {
                                // §905
                                self.confusion(1312i32);
                            }
                        }
                        // §931
                        match __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_rh() {
                            math_char | math_text_char => {
                                // §932
                                {
                                    self.fetch((q).wrapping_add(1i32));
                                    if (self.cur_i.b0() > min_quarterword) {
                                        {
                                            delta = (*self.font_info.at::<8000001>(crate::ix::U((((*self.italic_base.at::<9001>(crate::ix::U((self.cur_f) as usize)))).wrapping_add((self.cur_i.b2() / 4i32))) as usize))).int();
                                            p = self.new_character(self.cur_f, self.cur_c);
                                            if ((__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_rh() == math_text_char) && ((*self.font_info.at::<8000001>(crate::ix::U(((space_code).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((self.cur_f) as usize))))) as usize))).int() != 0i32)) {
                                                delta = 0i32;
                                            }
                                            if ((__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].hh_rh() == empty) && (delta != 0i32)) {
                                                {
                                                    { let __v1077 = self.new_kern(delta); __av_mem[crate::ix::U((p) as usize)].set_hh_rh(__v1077); }
                                                    delta = 0i32;
                                                }
                                            }
                                        }
                                    } else {
                                        p = null;
                                    }
                                }
                            }
                            empty => {
                                // §931
                                p = null;
                            }
                            sub_box => {
                                p = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_lh();
                            }
                            sub_mlist => {
                                {
                                    self.cur_mlist = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_lh();
                                    save_style = self.cur_style;
                                    self.mlist_penalties = false;
                                    self.mlist_to_hlist();
                                    self.cur_style = save_style;
                                    // §880
                                    {
                                        if (self.cur_style < script_style) {
                                            self.cur_size = text_size;
                                        } else {
                                            self.cur_size = (16i32).wrapping_mul(((self.cur_style).wrapping_sub(2i32) / 2i32));
                                        }
                                        self.cur_mu = self.x_over_n((*self.font_info.at::<8000001>(crate::ix::U(((6i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27695i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int(), 18i32);
                                    }
                                    // §931
                                    p = self.hpack(__av_mem[crate::ix::U((temp_head) as usize)].hh_rh(), 0i32, additional);
                                }
                            }
                            _ => {
                                self.confusion(1313i32);
                            }
                        }
                        __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_int(p);
                        if ((__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].hh_rh() == empty) && (__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_rh() == empty)) {
                            { __goto_1 = 1; continue 'l_dispatch_1; }
                        }
                        self.make_scripts(q, delta);
                    }
                    if __goto_1 <= 1 { // L82
                        // §904
                        z = self.hpack(__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int(), 0i32, additional);
                        if (__av_mem[crate::ix::U(((z).wrapping_add(3i32)) as usize)].int() > max_h) {
                            max_h = __av_mem[crate::ix::U(((z).wrapping_add(3i32)) as usize)].int();
                        }
                        if (__av_mem[crate::ix::U(((z).wrapping_add(2i32)) as usize)].int() > max_d) {
                            max_d = __av_mem[crate::ix::U(((z).wrapping_add(2i32)) as usize)].int();
                        }
                        self.free_node(z, box_node_size);
                    }
                    if __goto_1 <= 2 { // L80
                        r = q;
                        r_type = __av_mem[crate::ix::U((r) as usize)].hh_b0();
                        if (r_type == right_noad) {
                            {
                                r_type = left_noad;
                                self.cur_style = style;
                                // §880
                                {
                                    if (self.cur_style < script_style) {
                                        self.cur_size = text_size;
                                    } else {
                                        self.cur_size = (16i32).wrapping_mul(((self.cur_style).wrapping_sub(2i32) / 2i32));
                                    }
                                    self.cur_mu = self.x_over_n((*self.font_info.at::<8000001>(crate::ix::U(((6i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27695i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int(), 18i32);
                                }
                            }
                        }
                    }
                    if __goto_1 <= 3 { // L81
                        // §904
                        q = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                    }
                    break 'l_dispatch_1;
                }
            }
        }
        // §906
        if (r_type == bin_noad) {
            __av_mem[crate::ix::U((r) as usize)].set_hh_b0(ord_noad);
        }
        // §937
        p = temp_head;
        __av_mem[crate::ix::U((p) as usize)].set_hh_rh(null);
        q = mlist;
        r_type = 0i32;
        self.cur_style = style;
        // §880
        {
            if (self.cur_style < script_style) {
                self.cur_size = text_size;
            } else {
                self.cur_size = (16i32).wrapping_mul(((self.cur_style).wrapping_sub(2i32) / 2i32));
            }
            self.cur_mu = self.x_over_n((*self.font_info.at::<8000001>(crate::ix::U(((6i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27695i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int(), 18i32);
        }
        // §937
        while (q != null) {
            {
                'l_done_f: {
                    'l_L83_f: {
                        // §938
                        t = ord_noad;
                        s = noad_size;
                        pen = inf_penalty;
                        match __av_mem[crate::ix::U((q) as usize)].hh_b0() {
                            op_noad | open_noad | close_noad | punct_noad | inner_noad => {
                                t = __av_mem[crate::ix::U((q) as usize)].hh_b0();
                            }
                            bin_noad => {
                                {
                                    t = bin_noad;
                                    pen = __av_eqtb[crate::ix::U(((29286i32) - 1) as usize)].int();
                                }
                            }
                            rel_noad => {
                                {
                                    t = rel_noad;
                                    pen = __av_eqtb[crate::ix::U(((29287i32) - 1) as usize)].int();
                                }
                            }
                            ord_noad | vcenter_noad | over_noad | under_noad => {
                            }
                            radical_noad => {
                                s = radical_noad_size;
                            }
                            accent_noad => {
                                s = accent_noad_size;
                            }
                            fraction_noad => {
                                s = fraction_noad_size;
                            }
                            left_noad | right_noad => {
                                t = self.make_left_right(q, style, max_d, max_h);
                            }
                            style_node => {
                                // §940
                                {
                                    self.cur_style = __av_mem[crate::ix::U((q) as usize)].hh_b1();
                                    s = style_node_size;
                                    // §880
                                    {
                                        if (self.cur_style < script_style) {
                                            self.cur_size = text_size;
                                        } else {
                                            self.cur_size = (16i32).wrapping_mul(((self.cur_style).wrapping_sub(2i32) / 2i32));
                                        }
                                        self.cur_mu = self.x_over_n((*self.font_info.at::<8000001>(crate::ix::U(((6i32).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U((((27695i32).wrapping_add(self.cur_size)) - 1) as usize)].hh_rh()) as usize))))) as usize))).int(), 18i32);
                                    }
                                    // §940
                                    break 'l_L83_f;
                                }
                            }
                            whatsit_node | penalty_node | rule_node | disc_node | adjust_node | ins_node | mark_node | glue_node | kern_node => {
                                // §938
                                {
                                    __av_mem[crate::ix::U((p) as usize)].set_hh_rh(q);
                                    p = q;
                                    q = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                                    __av_mem[crate::ix::U((p) as usize)].set_hh_rh(null);
                                    break 'l_done_f;
                                }
                            }
                            _ => {
                                self.confusion(1314i32);
                            }
                        }
                        // §943
                        if (r_type > 0i32) {
                            {
                                match (*self.str_pool.at::<6250001>(crate::ix::U(((((r_type).wrapping_mul(8i32)).wrapping_add(t)).wrapping_add(self.magic_offset)) as usize))) {
                                    48 => {
                                        x = 0i32;
                                    }
                                    49 => {
                                        if (self.cur_style < script_style) {
                                            x = thin_mu_skip_code;
                                        } else {
                                            x = 0i32;
                                        }
                                    }
                                    50 => {
                                        x = thin_mu_skip_code;
                                    }
                                    51 => {
                                        if (self.cur_style < script_style) {
                                            x = med_mu_skip_code;
                                        } else {
                                            x = 0i32;
                                        }
                                    }
                                    52 => {
                                        if (self.cur_style < script_style) {
                                            x = thick_mu_skip_code;
                                        } else {
                                            x = 0i32;
                                        }
                                    }
                                    _ => {
                                        self.confusion(1316i32);
                                    }
                                }
                                if (x != 0i32) {
                                    {
                                        y = self.math_glue(__av_eqtb[crate::ix::U((((glue_base).wrapping_add(x)) - 1) as usize)].hh_rh(), self.cur_mu);
                                        z = self.new_glue(y);
                                        __av_mem[crate::ix::U((y) as usize)].set_hh_rh(null);
                                        __av_mem[crate::ix::U((p) as usize)].set_hh_rh(z);
                                        p = z;
                                        __av_mem[crate::ix::U((z) as usize)].set_hh_b1((x).wrapping_add(1i32));
                                    }
                                }
                            }
                        }
                        // §944
                        if (__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int() != null) {
                            {
                                { let __v1078 = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int(); __av_mem[crate::ix::U((p) as usize)].set_hh_rh(__v1078); }
                                loop {
                                    p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                                    if (__av_mem[crate::ix::U((p) as usize)].hh_rh() == null) { break; }
                                }
                            }
                        }
                        if penalties {
                            if (__av_mem[crate::ix::U((q) as usize)].hh_rh() != null) {
                                if (pen < inf_penalty) {
                                    {
                                        r_type = __av_mem[crate::ix::U((__av_mem[crate::ix::U((q) as usize)].hh_rh()) as usize)].hh_b0();
                                        if (r_type != penalty_node) {
                                            if (r_type != rel_noad) {
                                                {
                                                    z = self.new_penalty(pen);
                                                    __av_mem[crate::ix::U((p) as usize)].set_hh_rh(z);
                                                    p = z;
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        // §937
                        if (__av_mem[crate::ix::U((q) as usize)].hh_b0() == right_noad) {
                            t = open_noad;
                        }
                        r_type = t;
                    }
                    r = q;
                    q = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                    self.free_node(r, s);
                }
            }
        }
    }

    /// Alignment stack maintenance is handled by a pair of trivial routines
    /// called `push_alignment` and `pop_alignment`.
    // §949
    pub fn push_alignment(&mut self) {
        let mut p: halfword = 0; // §949
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        p = self.get_node(align_stack_node_size);
        { let __v1079 = self.align_ptr; __av_mem[crate::ix::U((p) as usize)].set_hh_rh(__v1079); }
        { let __v1080 = self.cur_align; __av_mem[crate::ix::U((p) as usize)].set_hh_lh(__v1080); }
        { let __v1081 = __av_mem[crate::ix::U((align_head) as usize)].hh_rh(); __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_hh_lh(__v1081); }
        { let __v1082 = self.cur_span; __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_hh_rh(__v1082); }
        { let __v1083 = self.cur_loop; __av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].set_int(__v1083); }
        { let __v1084 = self.align_state; __av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].set_int(__v1084); }
        { let __v1085 = self.cur_head; __av_mem[crate::ix::U(((p).wrapping_add(4i32)) as usize)].set_hh_lh(__v1085); }
        { let __v1086 = self.cur_tail; __av_mem[crate::ix::U(((p).wrapping_add(4i32)) as usize)].set_hh_rh(__v1086); }
        { let __v1087 = self.cur_pre_head; __av_mem[crate::ix::U(((p).wrapping_add(5i32)) as usize)].set_hh_lh(__v1087); }
        { let __v1088 = self.cur_pre_tail; __av_mem[crate::ix::U(((p).wrapping_add(5i32)) as usize)].set_hh_rh(__v1088); }
        self.align_ptr = p;
        self.cur_head = self.get_avail();
        self.cur_pre_head = self.get_avail();
    }

    /// Alignment stack maintenance is handled by a pair of trivial routines
    /// called `push_alignment` and `pop_alignment`.
    // §949
    pub fn pop_alignment(&mut self) {
        let mut p: halfword = 0; // §949
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        {
            { let __ix1089 = self.cur_head; let __v1090 = self.avail; __av_mem[crate::ix::U((__ix1089) as usize)].set_hh_rh(__v1090); }
            self.avail = self.cur_head;
        }
        {
            { let __ix1091 = self.cur_pre_head; let __v1092 = self.avail; __av_mem[crate::ix::U((__ix1091) as usize)].set_hh_rh(__v1092); }
            self.avail = self.cur_pre_head;
        }
        p = self.align_ptr;
        self.cur_tail = __av_mem[crate::ix::U(((p).wrapping_add(4i32)) as usize)].hh_rh();
        self.cur_head = __av_mem[crate::ix::U(((p).wrapping_add(4i32)) as usize)].hh_lh();
        self.cur_pre_tail = __av_mem[crate::ix::U(((p).wrapping_add(5i32)) as usize)].hh_rh();
        self.cur_pre_head = __av_mem[crate::ix::U(((p).wrapping_add(5i32)) as usize)].hh_lh();
        self.align_state = __av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int();
        self.cur_loop = __av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].int();
        self.cur_span = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh();
        { let __v1093 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_lh(); __av_mem[crate::ix::U((align_head) as usize)].set_hh_rh(__v1093); }
        self.cur_align = __av_mem[crate::ix::U((p) as usize)].hh_lh();
        self.align_ptr = __av_mem[crate::ix::U((p) as usize)].hh_rh();
        self.free_node(p, align_stack_node_size);
    }

    /// The preamble is copied directly, except that \.{\\tabskip} causes a change
    /// to the tabskip glue, thereby possibly expanding macros that immediately
    /// follow it. An appearance of \.{\\span} also causes such an expansion.
    /// Note that if the preamble contains `\.{\\global\\tabskip}', the `\.{\\global}'
    /// token survives in the preamble and the `\.{\\tabskip}' defines new
    /// tabskip glue (locally).
    /// @<Declare the procedure called `get_preamble_token`
    // §959
    pub fn get_preamble_token(&mut self) {
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        'l_restart_b: loop {
            self.get_token();
            while ((self.cur_chr == span_code) && (self.cur_cmd == tab_mark)) {
                {
                    self.get_token();
                    if (self.cur_cmd > max_command) {
                        {
                            self.expand();
                            self.get_token();
                        }
                    }
                }
            }
            if (self.cur_cmd == endv) {
                self.fatal_error(689i32);
            }
            if ((self.cur_cmd == assign_glue) && (self.cur_chr == 26639i32)) {
                {
                    self.scan_optional_equals();
                    self.scan_glue(glue_val);
                    if (__av_eqtb[crate::ix::U(((29320i32) - 1) as usize)].int() > 0i32) {
                        self.geq_define(26639i32, glue_ref, self.cur_val);
                    } else {
                        self.eq_define(26639i32, glue_ref, self.cur_val);
                    }
                    continue 'l_restart_b;
                }
            }
            break 'l_restart_b;
        }
    }

    /// When \.{\\halign} or \.{\\valign} has been scanned in an appropriate
    /// mode, \TeX\ calls `init_align`, whose task is to get everything off to a
    /// good start. This mostly involves scanning the preamble and putting its
    /// information into the preamble list.
    // §951
    pub fn init_align(&mut self) {
        let mut save_cs_ptr: halfword = 0; // §951
        let mut p: halfword = 0; // §951
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_done_f: {
            save_cs_ptr = self.cur_cs;
            self.push_alignment();
            self.align_state = (1000000i32).wrapping_neg();
            // §953
            if ((self.cur_list.mode_field == mmode) && ((self.cur_list.tail_field != self.cur_list.head_field) || (self.cur_list.aux_field.int() != null))) {
                {
                    {
                        self.dg_mark();
                        if (self.interaction == error_stop_mode) {
                        }
                        if self.file_line_error_style_p {
                            self.print_file_line();
                        } else {
                            self.print_nl(264i32);
                        }
                        self.print(792i32);
                    }
                    self.print_esc(608i32);
                    self.print(1317i32);
                    {
                        self.help_ptr = 3i32;
                        self.help_line[crate::ix::U((2i32) as usize)] = 1318i32;
                        self.help_line[crate::ix::U((1i32) as usize)] = 1319i32;
                        self.help_line[crate::ix::U((0i32) as usize)] = 1320i32;
                    }
                    self.error();
                    self.flush_math();
                }
            }
            // §951
            self.push_nest();
            // §952
            if (self.cur_list.mode_field == mmode) {
                {
                    self.cur_list.mode_field = (1i32).wrapping_neg();
                    { let __v1094 = (*self.nest.at::<1001>(crate::ix::U(((self.nest_ptr).wrapping_sub(2i32)) as usize))).aux_field.int(); self.cur_list.aux_field.set_int(__v1094); }
                }
            } else {
                if (self.cur_list.mode_field > 0i32) {
                    self.cur_list.mode_field = (self.cur_list.mode_field).wrapping_neg();
                }
            }
            // §951
            self.scan_spec(align_group, false);
            // §954
            __av_mem[crate::ix::U((align_head) as usize)].set_hh_rh(null);
            self.cur_align = align_head;
            self.cur_loop = null;
            self.scanner_status = aligning;
            self.warning_index = save_cs_ptr;
            self.align_state = (1000000i32).wrapping_neg();
            while true {
                {
                    'l_done2_f: {
                        'l_done1_f: {
                            // §955
                            { let __ix1095 = self.cur_align; let __v1096 = self.new_param_glue(tab_skip_code); __av_mem[crate::ix::U((__ix1095) as usize)].set_hh_rh(__v1096); }
                            self.cur_align = __av_mem[crate::ix::U((self.cur_align) as usize)].hh_rh();
                            // §954
                            if (self.cur_cmd == car_ret) {
                                break 'l_done_f;
                            }
                            // §960
                            p = hold_head;
                            __av_mem[crate::ix::U((p) as usize)].set_hh_rh(null);
                            while true {
                                {
                                    self.get_preamble_token();
                                    if (self.cur_cmd == mac_param) {
                                        break 'l_done1_f;
                                    }
                                    if (((self.cur_cmd <= car_ret) && (self.cur_cmd >= tab_mark)) && (self.align_state == (1000000i32).wrapping_neg())) {
                                        if (((p == hold_head) && (self.cur_loop == null)) && (self.cur_cmd == tab_mark)) {
                                            self.cur_loop = self.cur_align;
                                        } else {
                                            {
                                                {
                                                    self.dg_mark();
                                                    if (self.interaction == error_stop_mode) {
                                                    }
                                                    if self.file_line_error_style_p {
                                                        self.print_file_line();
                                                    } else {
                                                        self.print_nl(264i32);
                                                    }
                                                    self.print(1326i32);
                                                }
                                                {
                                                    self.help_ptr = 3i32;
                                                    self.help_line[crate::ix::U((2i32) as usize)] = 1327i32;
                                                    self.help_line[crate::ix::U((1i32) as usize)] = 1328i32;
                                                    self.help_line[crate::ix::U((0i32) as usize)] = 1329i32;
                                                }
                                                self.back_error();
                                                break 'l_done1_f;
                                            }
                                        }
                                    } else {
                                        if ((self.cur_cmd != spacer) || (p != hold_head)) {
                                            {
                                                { let __v1097 = self.get_avail(); __av_mem[crate::ix::U((p) as usize)].set_hh_rh(__v1097); }
                                                p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                                                { let __v1098 = self.cur_tok; __av_mem[crate::ix::U((p) as usize)].set_hh_lh(__v1098); }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        // §956
                        { let __ix1099 = self.cur_align; let __v1100 = self.new_null_box(); __av_mem[crate::ix::U((__ix1099) as usize)].set_hh_rh(__v1100); }
                        self.cur_align = __av_mem[crate::ix::U((self.cur_align) as usize)].hh_rh();
                        { let __ix1101 = self.cur_align; __av_mem[crate::ix::U((__ix1101) as usize)].set_hh_lh(end_span); }
                        { let __ix1102 = (self.cur_align).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1102) as usize)].set_int((1073741824i32).wrapping_neg()); }
                        { let __ix1103 = (self.cur_align).wrapping_add(3i32); let __v1104 = __av_mem[crate::ix::U((hold_head) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1103) as usize)].set_int(__v1104); }
                        // §961
                        p = hold_head;
                        __av_mem[crate::ix::U((p) as usize)].set_hh_rh(null);
                        while true {
                            {
                                'l_continue_b: loop {
                                    self.get_preamble_token();
                                    if (((self.cur_cmd <= car_ret) && (self.cur_cmd >= tab_mark)) && (self.align_state == (1000000i32).wrapping_neg())) {
                                        break 'l_done2_f;
                                    }
                                    if (self.cur_cmd == mac_param) {
                                        {
                                            {
                                                self.dg_mark();
                                                if (self.interaction == error_stop_mode) {
                                                }
                                                if self.file_line_error_style_p {
                                                    self.print_file_line();
                                                } else {
                                                    self.print_nl(264i32);
                                                }
                                                self.print(1330i32);
                                            }
                                            {
                                                self.help_ptr = 3i32;
                                                self.help_line[crate::ix::U((2i32) as usize)] = 1327i32;
                                                self.help_line[crate::ix::U((1i32) as usize)] = 1328i32;
                                                self.help_line[crate::ix::U((0i32) as usize)] = 1331i32;
                                            }
                                            self.error();
                                            continue 'l_continue_b;
                                        }
                                    }
                                    { let __v1105 = self.get_avail(); __av_mem[crate::ix::U((p) as usize)].set_hh_rh(__v1105); }
                                    p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                                    { let __v1106 = self.cur_tok; __av_mem[crate::ix::U((p) as usize)].set_hh_lh(__v1106); }
                                    break 'l_continue_b;
                                }
                            }
                        }
                    }
                    { let __v1107 = self.get_avail(); __av_mem[crate::ix::U((p) as usize)].set_hh_rh(__v1107); }
                    p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                    __av_mem[crate::ix::U((p) as usize)].set_hh_lh(end_template_token);
                    // §956
                    { let __ix1108 = (self.cur_align).wrapping_add(2i32); let __v1109 = __av_mem[crate::ix::U((hold_head) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1108) as usize)].set_int(__v1109); }
                }
            }
        }
        // §954
        self.scanner_status = normal;
        // §951
        self.new_save_level(align_group);
        if (__av_eqtb[crate::ix::U(((every_cr_loc) - 1) as usize)].hh_rh() != null) {
            self.begin_token_list(__av_eqtb[crate::ix::U(((every_cr_loc) - 1) as usize)].hh_rh(), every_cr_text);
        }
        self.align_peek();
    }

    /// The parameter to `init_span` is a pointer to the alignrecord where the
    /// next column or group of columns will begin. A new semantic level is
    /// entered, so that the columns will generate a list for subsequent packaging.
    /// @<Declare the procedure called `init_span`
    // §964
    pub fn init_span(&mut self, mut p: halfword) {
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        self.push_nest();
        if (self.cur_list.mode_field == (105i32).wrapping_neg()) {
            self.cur_list.aux_field.set_hh_lh(1000i32);
        } else {
            {
                { let __v1110 = __av_eqtb[crate::ix::U(((29935i32) - 1) as usize)].int(); self.cur_list.aux_field.set_int(__v1110); }
                self.normal_paragraph();
            }
        }
        self.cur_span = p;
    }

    /// To start a row (i.e., a `row' that rhymes with `dough' but not with `bough'),
    /// we enter a new semantic level, copy the first tabskip glue, and change
    /// from internal vertical mode to restricted horizontal mode or vice versa.
    /// The `space_factor` and `prev_depth` are not used on this semantic level,
    /// but we clear them to zero just to be tidy.
    // §963
    pub fn init_row(&mut self) {
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        self.push_nest();
        self.cur_list.mode_field = ((106i32).wrapping_neg()).wrapping_sub(self.cur_list.mode_field);
        if (self.cur_list.mode_field == (105i32).wrapping_neg()) {
            self.cur_list.aux_field.set_hh_lh(0i32);
        } else {
            self.cur_list.aux_field.set_int(0i32);
        }
        {
            self.prev_tail = self.cur_list.tail_field;
            { let __ix1111 = self.cur_list.tail_field; let __v1112 = self.new_glue(__av_mem[crate::ix::U(((__av_mem[crate::ix::U((align_head) as usize)].hh_rh()).wrapping_add(1i32)) as usize)].hh_lh()); __av_mem[crate::ix::U((__ix1111) as usize)].set_hh_rh(__v1112); }
            self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
        }
        { let __ix1113 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1113) as usize)].set_hh_b1(12i32); }
        self.cur_align = __av_mem[crate::ix::U((__av_mem[crate::ix::U((align_head) as usize)].hh_rh()) as usize)].hh_rh();
        self.cur_tail = self.cur_head;
        self.cur_pre_tail = self.cur_pre_head;
        self.init_span(self.cur_align);
    }

    /// When a column begins, we assume that `cur_cmd` is either `omit` or else
    /// the current token should be put back into the input until the \<u_j>
    /// template has been scanned.  (Note that `cur_cmd` might be `tab_mark` or
    /// `car_ret`.)  We also assume that `align_state` is approximately 1000000 at
    /// this time.  We remain in the same mode, and start the template if it is
    /// called for.
    // §965
    pub fn init_col(&mut self) {
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        { let __ix1114 = (self.cur_align).wrapping_add(5i32); let __v1115 = self.cur_cmd; __av_mem[crate::ix::U((__ix1114) as usize)].set_hh_lh(__v1115); }
        if (self.cur_cmd == omit) {
            self.align_state = 0i32;
        } else {
            {
                self.back_input();
                self.begin_token_list(__av_mem[crate::ix::U(((self.cur_align).wrapping_add(3i32)) as usize)].int(), u_template);
            }
        }
    }

    /// When the `endv` command at the end of a \<v_j> template comes through the
    /// scanner, things really start to happen; and it is the `fin_col` routine
    /// that makes them happen. This routine returns `true` if a row as well as a
    /// column has been finished.
    // §968
    pub fn fin_col(&mut self) -> bool {
        let mut fin_col: bool = false;
        let mut p: halfword = 0; // §968
        let mut q: halfword = 0; // §968
        let mut r: halfword = 0; // §968
        let mut s: halfword = 0; // §968
        let mut u: halfword = 0; // §968
        let mut w: scaled = 0; // §968
        let mut o: glue_ord = 0; // §968
        let mut n: halfword = 0; // §968
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            if (self.cur_align == null) {
                self.confusion(1332i32);
            }
            q = __av_mem[crate::ix::U((self.cur_align) as usize)].hh_rh();
            if (q == null) {
                self.confusion(1332i32);
            }
            if (self.align_state < 500000i32) {
                self.fatal_error(689i32);
            }
            p = __av_mem[crate::ix::U((q) as usize)].hh_rh();
            // §969
            if ((p == null) && (__av_mem[crate::ix::U(((self.cur_align).wrapping_add(5i32)) as usize)].hh_lh() < cr_code)) {
                if (self.cur_loop != null) {
                    // §970
                    {
                        { let __v1116 = self.new_null_box(); __av_mem[crate::ix::U((q) as usize)].set_hh_rh(__v1116); }
                        p = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                        __av_mem[crate::ix::U((p) as usize)].set_hh_lh(end_span);
                        __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_int((1073741824i32).wrapping_neg());
                        self.cur_loop = __av_mem[crate::ix::U((self.cur_loop) as usize)].hh_rh();
                        // §971
                        q = hold_head;
                        r = __av_mem[crate::ix::U(((self.cur_loop).wrapping_add(3i32)) as usize)].int();
                        while (r != null) {
                            {
                                { let __v1117 = self.get_avail(); __av_mem[crate::ix::U((q) as usize)].set_hh_rh(__v1117); }
                                q = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                                { let __v1118 = __av_mem[crate::ix::U((r) as usize)].hh_lh(); __av_mem[crate::ix::U((q) as usize)].set_hh_lh(__v1118); }
                                r = __av_mem[crate::ix::U((r) as usize)].hh_rh();
                            }
                        }
                        __av_mem[crate::ix::U((q) as usize)].set_hh_rh(null);
                        { let __v1119 = __av_mem[crate::ix::U((hold_head) as usize)].hh_rh(); __av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].set_int(__v1119); }
                        q = hold_head;
                        r = __av_mem[crate::ix::U(((self.cur_loop).wrapping_add(2i32)) as usize)].int();
                        while (r != null) {
                            {
                                { let __v1120 = self.get_avail(); __av_mem[crate::ix::U((q) as usize)].set_hh_rh(__v1120); }
                                q = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                                { let __v1121 = __av_mem[crate::ix::U((r) as usize)].hh_lh(); __av_mem[crate::ix::U((q) as usize)].set_hh_lh(__v1121); }
                                r = __av_mem[crate::ix::U((r) as usize)].hh_rh();
                            }
                        }
                        __av_mem[crate::ix::U((q) as usize)].set_hh_rh(null);
                        { let __v1122 = __av_mem[crate::ix::U((hold_head) as usize)].hh_rh(); __av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].set_int(__v1122); }
                        // §970
                        self.cur_loop = __av_mem[crate::ix::U((self.cur_loop) as usize)].hh_rh();
                        { let __v1123 = self.new_glue(__av_mem[crate::ix::U(((self.cur_loop).wrapping_add(1i32)) as usize)].hh_lh()); __av_mem[crate::ix::U((p) as usize)].set_hh_rh(__v1123); }
                        { let __ix1124 = __av_mem[crate::ix::U((p) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1124) as usize)].set_hh_b1(12i32); }
                    }
                } else {
                    // §969
                    {
                        {
                            self.dg_mark();
                            if (self.interaction == error_stop_mode) {
                            }
                            if self.file_line_error_style_p {
                                self.print_file_line();
                            } else {
                                self.print_nl(264i32);
                            }
                            self.print(1333i32);
                        }
                        self.print_esc(1322i32);
                        {
                            self.help_ptr = 3i32;
                            self.help_line[crate::ix::U((2i32) as usize)] = 1334i32;
                            self.help_line[crate::ix::U((1i32) as usize)] = 1335i32;
                            self.help_line[crate::ix::U((0i32) as usize)] = 1336i32;
                        }
                        { let __ix1125 = (self.cur_align).wrapping_add(5i32); __av_mem[crate::ix::U((__ix1125) as usize)].set_hh_lh(cr_code); }
                        self.error();
                    }
                }
            }
            // §968
            if (__av_mem[crate::ix::U(((self.cur_align).wrapping_add(5i32)) as usize)].hh_lh() != span_code) {
                {
                    self.unsave();
                    self.new_save_level(align_group);
                    // §973
                    {
                        if (self.cur_list.mode_field == (105i32).wrapping_neg()) {
                            {
                                self.adjust_tail = self.cur_tail;
                                self.pre_adjust_tail = self.cur_pre_tail;
                                u = self.hpack(__av_mem[crate::ix::U((self.cur_list.head_field) as usize)].hh_rh(), 0i32, additional);
                                w = __av_mem[crate::ix::U(((u).wrapping_add(1i32)) as usize)].int();
                                self.cur_tail = self.adjust_tail;
                                self.adjust_tail = null;
                                self.cur_pre_tail = self.pre_adjust_tail;
                                self.pre_adjust_tail = null;
                            }
                        } else {
                            {
                                u = self.vpackage(__av_mem[crate::ix::U((self.cur_list.head_field) as usize)].hh_rh(), 0i32, additional, 0i32);
                                w = __av_mem[crate::ix::U(((u).wrapping_add(3i32)) as usize)].int();
                            }
                        }
                        n = min_quarterword;
                        if (self.cur_span != self.cur_align) {
                            // §975
                            {
                                q = self.cur_span;
                                loop {
                                    n = (n).wrapping_add(1i32);
                                    q = __av_mem[crate::ix::U((__av_mem[crate::ix::U((q) as usize)].hh_rh()) as usize)].hh_rh();
                                    if (q == self.cur_align) { break; }
                                }
                                if (n > max_quarterword) {
                                    self.confusion(1337i32);
                                }
                                q = self.cur_span;
                                while (__av_mem[crate::ix::U((__av_mem[crate::ix::U((q) as usize)].hh_lh()) as usize)].hh_rh() < n) {
                                    q = __av_mem[crate::ix::U((q) as usize)].hh_lh();
                                }
                                if (__av_mem[crate::ix::U((__av_mem[crate::ix::U((q) as usize)].hh_lh()) as usize)].hh_rh() > n) {
                                    {
                                        s = self.get_node(span_node_size);
                                        { let __v1126 = __av_mem[crate::ix::U((q) as usize)].hh_lh(); __av_mem[crate::ix::U((s) as usize)].set_hh_lh(__v1126); }
                                        __av_mem[crate::ix::U((s) as usize)].set_hh_rh(n);
                                        __av_mem[crate::ix::U((q) as usize)].set_hh_lh(s);
                                        __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].set_int(w);
                                    }
                                } else {
                                    if (__av_mem[crate::ix::U(((__av_mem[crate::ix::U((q) as usize)].hh_lh()).wrapping_add(1i32)) as usize)].int() < w) {
                                        { let __ix1127 = (__av_mem[crate::ix::U((q) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1127) as usize)].set_int(w); }
                                    }
                                }
                            }
                        } else {
                            // §973
                            if (w > __av_mem[crate::ix::U(((self.cur_align).wrapping_add(1i32)) as usize)].int()) {
                                { let __ix1128 = (self.cur_align).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1128) as usize)].set_int(w); }
                            }
                        }
                        __av_mem[crate::ix::U((u) as usize)].set_hh_b0(unset_node);
                        __av_mem[crate::ix::U((u) as usize)].set_hh_b1(n);
                        // §836
                        if ((*self.total_stretch.at::<4>(crate::ix::U((filll) as usize))) != 0i32) {
                            o = filll;
                        } else {
                            if ((*self.total_stretch.at::<4>(crate::ix::U((fill) as usize))) != 0i32) {
                                o = fill;
                            } else {
                                if ((*self.total_stretch.at::<4>(crate::ix::U((fil) as usize))) != 0i32) {
                                    o = fil;
                                } else {
                                    o = normal;
                                }
                            }
                        }
                        // §973
                        __av_mem[crate::ix::U(((u).wrapping_add(5i32)) as usize)].set_hh_b1(o);
                        { let __v1129 = (*self.total_stretch.at::<4>(crate::ix::U((o) as usize))); __av_mem[crate::ix::U(((u).wrapping_add(6i32)) as usize)].set_int(__v1129); }
                        // §842
                        if ((*self.total_shrink.at::<4>(crate::ix::U((filll) as usize))) != 0i32) {
                            o = filll;
                        } else {
                            if ((*self.total_shrink.at::<4>(crate::ix::U((fill) as usize))) != 0i32) {
                                o = fill;
                            } else {
                                if ((*self.total_shrink.at::<4>(crate::ix::U((fil) as usize))) != 0i32) {
                                    o = fil;
                                } else {
                                    o = normal;
                                }
                            }
                        }
                        // §973
                        __av_mem[crate::ix::U(((u).wrapping_add(5i32)) as usize)].set_hh_b0(o);
                        { let __v1130 = (*self.total_shrink.at::<4>(crate::ix::U((o) as usize))); __av_mem[crate::ix::U(((u).wrapping_add(4i32)) as usize)].set_int(__v1130); }
                        self.pop_nest();
                        { let __ix1131 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1131) as usize)].set_hh_rh(u); }
                        self.cur_list.tail_field = u;
                    }
                    // §972
                    {
                        self.prev_tail = self.cur_list.tail_field;
                        { let __ix1132 = self.cur_list.tail_field; let __v1133 = self.new_glue(__av_mem[crate::ix::U(((__av_mem[crate::ix::U((self.cur_align) as usize)].hh_rh()).wrapping_add(1i32)) as usize)].hh_lh()); __av_mem[crate::ix::U((__ix1132) as usize)].set_hh_rh(__v1133); }
                        self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                    }
                    { let __ix1134 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1134) as usize)].set_hh_b1(12i32); }
                    // §968
                    if (__av_mem[crate::ix::U(((self.cur_align).wrapping_add(5i32)) as usize)].hh_lh() >= cr_code) {
                        {
                            fin_col = true;
                            break 'l_exit_f;
                        }
                    }
                    self.init_span(p);
                }
            }
            self.align_state = 1000000i32;
            loop {
                self.get_x_or_protected();
                if (self.cur_cmd != spacer) { break; }
            }
            self.cur_align = p;
            self.init_col();
            fin_col = false;
        }
        fin_col
    }

    /// At the end of a row, we append an unset box to the current vlist (for
    /// \.{\\halign}) or the current hlist (for \.{\\valign}). This unset box
    /// contains the unset boxes for the columns, separated by the tabskip glue.
    /// Everything will be set later.
    // §976
    pub fn fin_row(&mut self) {
        let mut p: halfword = 0; // §976
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if (self.cur_list.mode_field == (105i32).wrapping_neg()) {
            {
                p = self.hpack(__av_mem[crate::ix::U((self.cur_list.head_field) as usize)].hh_rh(), 0i32, additional);
                self.pop_nest();
                if (self.cur_pre_head != self.cur_pre_tail) {
                    {
                        { let __ix1135 = self.cur_list.tail_field; let __v1136 = __av_mem[crate::ix::U((self.cur_pre_head) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1135) as usize)].set_hh_rh(__v1136); }
                        self.cur_list.tail_field = self.cur_pre_tail;
                    }
                }
                self.append_to_vlist(p);
                if (self.cur_head != self.cur_tail) {
                    {
                        { let __ix1137 = self.cur_list.tail_field; let __v1138 = __av_mem[crate::ix::U((self.cur_head) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1137) as usize)].set_hh_rh(__v1138); }
                        self.cur_list.tail_field = self.cur_tail;
                    }
                }
            }
        } else {
            {
                p = self.vpackage(__av_mem[crate::ix::U((self.cur_list.head_field) as usize)].hh_rh(), 0i32, additional, max_dimen);
                self.pop_nest();
                { let __ix1139 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1139) as usize)].set_hh_rh(p); }
                self.cur_list.tail_field = p;
                self.cur_list.aux_field.set_hh_lh(1000i32);
            }
        }
        __av_mem[crate::ix::U((p) as usize)].set_hh_b0(unset_node);
        __av_mem[crate::ix::U(((p).wrapping_add(6i32)) as usize)].set_int(0i32);
        if (__av_eqtb[crate::ix::U(((every_cr_loc) - 1) as usize)].hh_rh() != null) {
            self.begin_token_list(__av_eqtb[crate::ix::U(((every_cr_loc) - 1) as usize)].hh_rh(), every_cr_text);
        }
        self.align_peek();
    }

    /// Finally, we will reach the end of the alignment, and we can breathe a
    /// sigh of relief that memory hasn't overflowed. All the unset boxes will now be
    /// set so that the columns line up, taking due account of spanned columns.
    // §977
    pub fn fin_align(&mut self) {
        let mut p: halfword = 0; // §977
        let mut q: halfword = 0; // §977
        let mut r: halfword = 0; // §977
        let mut s: halfword = 0; // §977
        let mut u: halfword = 0; // §977
        let mut v: halfword = 0; // §977
        let mut t: scaled = 0; // §977
        let mut w: scaled = 0; // §977
        let mut o: scaled = 0; // §977
        let mut n: halfword = 0; // §977
        let mut rule_save: scaled = 0; // §977
        let mut aux_save: memory_word = memory_word::default(); // §977
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if (self.cur_group != align_group) {
            self.confusion(1338i32);
        }
        self.unsave();
        if (self.cur_group != align_group) {
            self.confusion(1339i32);
        }
        self.unsave();
        if ((*self.nest.at::<1001>(crate::ix::U(((self.nest_ptr).wrapping_sub(1i32)) as usize))).mode_field == mmode) {
            o = __av_eqtb[crate::ix::U(((29918i32) - 1) as usize)].int();
        } else {
            o = 0i32;
        }
        // §978
        q = __av_mem[crate::ix::U((__av_mem[crate::ix::U((align_head) as usize)].hh_rh()) as usize)].hh_rh();
        loop {
            self.flush_list(__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int());
            self.flush_list(__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].int());
            p = __av_mem[crate::ix::U((__av_mem[crate::ix::U((q) as usize)].hh_rh()) as usize)].hh_rh();
            if (__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int() == (1073741824i32).wrapping_neg()) {
                // §979
                {
                    __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_int(0i32);
                    r = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                    s = __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].hh_lh();
                    if (s != zero_glue) {
                        {
                            { let __v1140 = (__av_mem[crate::ix::U((zero_glue) as usize)].hh_rh()).wrapping_add(1i32); __av_mem[crate::ix::U((zero_glue) as usize)].set_hh_rh(__v1140); }
                            self.delete_glue_ref(s);
                            __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].set_hh_lh(zero_glue);
                        }
                    }
                }
            }
            // §978
            if (__av_mem[crate::ix::U((q) as usize)].hh_lh() != end_span) {
                // §980
                {
                    t = (__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int()).wrapping_add(__av_mem[crate::ix::U(((__av_mem[crate::ix::U(((__av_mem[crate::ix::U((q) as usize)].hh_rh()).wrapping_add(1i32)) as usize)].hh_lh()).wrapping_add(1i32)) as usize)].int());
                    r = __av_mem[crate::ix::U((q) as usize)].hh_lh();
                    s = end_span;
                    __av_mem[crate::ix::U((s) as usize)].set_hh_lh(p);
                    n = 1i32;
                    loop {
                        { let __v1141 = (__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].int()).wrapping_sub(t); __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].set_int(__v1141); }
                        u = __av_mem[crate::ix::U((r) as usize)].hh_lh();
                        while (__av_mem[crate::ix::U((r) as usize)].hh_rh() > n) {
                            {
                                s = __av_mem[crate::ix::U((s) as usize)].hh_lh();
                                n = (__av_mem[crate::ix::U((__av_mem[crate::ix::U((s) as usize)].hh_lh()) as usize)].hh_rh()).wrapping_add(1i32);
                            }
                        }
                        if (__av_mem[crate::ix::U((r) as usize)].hh_rh() < n) {
                            {
                                { let __v1142 = __av_mem[crate::ix::U((s) as usize)].hh_lh(); __av_mem[crate::ix::U((r) as usize)].set_hh_lh(__v1142); }
                                __av_mem[crate::ix::U((s) as usize)].set_hh_lh(r);
                                { let __v1143 = (__av_mem[crate::ix::U((r) as usize)].hh_rh()).wrapping_sub(1i32); __av_mem[crate::ix::U((r) as usize)].set_hh_rh(__v1143); }
                                s = r;
                            }
                        } else {
                            {
                                if (__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].int() > __av_mem[crate::ix::U(((__av_mem[crate::ix::U((s) as usize)].hh_lh()).wrapping_add(1i32)) as usize)].int()) {
                                    { let __ix1144 = (__av_mem[crate::ix::U((s) as usize)].hh_lh()).wrapping_add(1i32); let __v1145 = __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].int(); __av_mem[crate::ix::U((__ix1144) as usize)].set_int(__v1145); }
                                }
                                self.free_node(r, span_node_size);
                            }
                        }
                        r = u;
                        if (r == end_span) { break; }
                    }
                }
            }
            // §978
            __av_mem[crate::ix::U((q) as usize)].set_hh_b0(unset_node);
            __av_mem[crate::ix::U((q) as usize)].set_hh_b1(min_quarterword);
            __av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].set_int(0i32);
            __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].set_int(0i32);
            __av_mem[crate::ix::U(((q).wrapping_add(5i32)) as usize)].set_hh_b1(normal);
            __av_mem[crate::ix::U(((q).wrapping_add(5i32)) as usize)].set_hh_b0(normal);
            __av_mem[crate::ix::U(((q).wrapping_add(6i32)) as usize)].set_int(0i32);
            __av_mem[crate::ix::U(((q).wrapping_add(4i32)) as usize)].set_int(0i32);
            q = p;
            if (q == null) { break; }
        }
        // §981
        self.save_ptr = (self.save_ptr).wrapping_sub(2i32);
        self.pack_begin_line = (self.cur_list.ml_field).wrapping_neg();
        self.ls_pack_tag = (*self.ls_nest_tag.at::<1001>(crate::ix::U((self.nest_ptr) as usize)));
        if (self.cur_list.mode_field == (1i32).wrapping_neg()) {
            {
                rule_save = __av_eqtb[crate::ix::U(((29919i32) - 1) as usize)].int();
                __av_eqtb[crate::ix::U(((29919i32) - 1) as usize)].set_int(0i32);
                p = self.hpack(__av_mem[crate::ix::U((align_head) as usize)].hh_rh(), (*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_add(1i32)) as usize))).int(), (*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_add(0i32)) as usize))).int());
                __av_eqtb[crate::ix::U(((29919i32) - 1) as usize)].set_int(rule_save);
            }
        } else {
            {
                q = __av_mem[crate::ix::U((__av_mem[crate::ix::U((align_head) as usize)].hh_rh()) as usize)].hh_rh();
                loop {
                    { let __v1146 = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int(); __av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].set_int(__v1146); }
                    __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_int(0i32);
                    q = __av_mem[crate::ix::U((__av_mem[crate::ix::U((q) as usize)].hh_rh()) as usize)].hh_rh();
                    if (q == null) { break; }
                }
                p = self.vpackage(__av_mem[crate::ix::U((align_head) as usize)].hh_rh(), (*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_add(1i32)) as usize))).int(), (*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_add(0i32)) as usize))).int(), max_dimen);
                q = __av_mem[crate::ix::U((__av_mem[crate::ix::U((align_head) as usize)].hh_rh()) as usize)].hh_rh();
                loop {
                    { let __v1147 = __av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int(); __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_int(__v1147); }
                    __av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].set_int(0i32);
                    q = __av_mem[crate::ix::U((__av_mem[crate::ix::U((q) as usize)].hh_rh()) as usize)].hh_rh();
                    if (q == null) { break; }
                }
            }
        }
        self.pack_begin_line = 0i32;
        // §982
        q = __av_mem[crate::ix::U((self.cur_list.head_field) as usize)].hh_rh();
        s = self.cur_list.head_field;
        while (q != null) {
            {
                if (!(q >= self.hi_mem_min)) {
                    if (__av_mem[crate::ix::U((q) as usize)].hh_b0() == unset_node) {
                        // §984
                        {
                            if (self.cur_list.mode_field == (1i32).wrapping_neg()) {
                                {
                                    __av_mem[crate::ix::U((q) as usize)].set_hh_b0(hlist_node);
                                    { let __v1148 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].int(); __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_int(__v1148); }
                                    if ((*self.nest.at::<1001>(crate::ix::U(((self.nest_ptr).wrapping_sub(1i32)) as usize))).mode_field == mmode) {
                                        __av_mem[crate::ix::U((q) as usize)].set_hh_b1(dlist);
                                    }
                                }
                            } else {
                                {
                                    __av_mem[crate::ix::U((q) as usize)].set_hh_b0(vlist_node);
                                    { let __v1149 = __av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int(); __av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].set_int(__v1149); }
                                }
                            }
                            { let __v1150 = __av_mem[crate::ix::U(((p).wrapping_add(5i32)) as usize)].hh_b1(); __av_mem[crate::ix::U(((q).wrapping_add(5i32)) as usize)].set_hh_b1(__v1150); }
                            { let __v1151 = __av_mem[crate::ix::U(((p).wrapping_add(5i32)) as usize)].hh_b0(); __av_mem[crate::ix::U(((q).wrapping_add(5i32)) as usize)].set_hh_b0(__v1151); }
                            { let __v1152 = __av_mem[crate::ix::U(((p).wrapping_add(6i32)) as usize)].gr(); __av_mem[crate::ix::U(((q).wrapping_add(6i32)) as usize)].set_gr(__v1152); }
                            __av_mem[crate::ix::U(((q).wrapping_add(4i32)) as usize)].set_int(o);
                            r = __av_mem[crate::ix::U((__av_mem[crate::ix::U(((q).wrapping_add(5i32)) as usize)].hh_rh()) as usize)].hh_rh();
                            s = __av_mem[crate::ix::U((__av_mem[crate::ix::U(((p).wrapping_add(5i32)) as usize)].hh_rh()) as usize)].hh_rh();
                            loop {
                                // §985
                                n = __av_mem[crate::ix::U((r) as usize)].hh_b1();
                                t = __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].int();
                                w = t;
                                u = hold_head;
                                __av_mem[crate::ix::U((r) as usize)].set_hh_b1(0i32);
                                while (n > min_quarterword) {
                                    {
                                        n = (n).wrapping_sub(1i32);
                                        // §986
                                        s = __av_mem[crate::ix::U((s) as usize)].hh_rh();
                                        v = __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_lh();
                                        { let __v1153 = self.new_glue(v); __av_mem[crate::ix::U((u) as usize)].set_hh_rh(__v1153); }
                                        u = __av_mem[crate::ix::U((u) as usize)].hh_rh();
                                        __av_mem[crate::ix::U((u) as usize)].set_hh_b1(12i32);
                                        t = (t).wrapping_add(__av_mem[crate::ix::U(((v).wrapping_add(1i32)) as usize)].int());
                                        if (__av_mem[crate::ix::U(((p).wrapping_add(5i32)) as usize)].hh_b0() == stretching) {
                                            {
                                                if (__av_mem[crate::ix::U((v) as usize)].hh_b0() == __av_mem[crate::ix::U(((p).wrapping_add(5i32)) as usize)].hh_b1()) {
                                                    t = (t).wrapping_add(crate::system::pas_round((__av_mem[crate::ix::U(((p).wrapping_add(6i32)) as usize)].gr() * ((__av_mem[crate::ix::U(((v).wrapping_add(2i32)) as usize)].int()) as f64))));
                                                }
                                            }
                                        } else {
                                            if (__av_mem[crate::ix::U(((p).wrapping_add(5i32)) as usize)].hh_b0() == shrinking) {
                                                {
                                                    if (__av_mem[crate::ix::U((v) as usize)].hh_b1() == __av_mem[crate::ix::U(((p).wrapping_add(5i32)) as usize)].hh_b1()) {
                                                        t = (t).wrapping_sub(crate::system::pas_round((__av_mem[crate::ix::U(((p).wrapping_add(6i32)) as usize)].gr() * ((__av_mem[crate::ix::U(((v).wrapping_add(3i32)) as usize)].int()) as f64))));
                                                    }
                                                }
                                            }
                                        }
                                        s = __av_mem[crate::ix::U((s) as usize)].hh_rh();
                                        { let __v1154 = self.new_null_box(); __av_mem[crate::ix::U((u) as usize)].set_hh_rh(__v1154); }
                                        u = __av_mem[crate::ix::U((u) as usize)].hh_rh();
                                        t = (t).wrapping_add(__av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].int());
                                        if (self.cur_list.mode_field == (1i32).wrapping_neg()) {
                                            { let __v1155 = __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].int(); __av_mem[crate::ix::U(((u).wrapping_add(1i32)) as usize)].set_int(__v1155); }
                                        } else {
                                            {
                                                __av_mem[crate::ix::U((u) as usize)].set_hh_b0(vlist_node);
                                                { let __v1156 = __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].int(); __av_mem[crate::ix::U(((u).wrapping_add(3i32)) as usize)].set_int(__v1156); }
                                            }
                                        }
                                    }
                                }
                                // §985
                                if (self.cur_list.mode_field == (1i32).wrapping_neg()) {
                                    // §987
                                    {
                                        { let __v1157 = __av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int(); __av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].set_int(__v1157); }
                                        { let __v1158 = __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].int(); __av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].set_int(__v1158); }
                                        if (t == __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].int()) {
                                            {
                                                __av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)].set_hh_b0(normal);
                                                __av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)].set_hh_b1(normal);
                                                __av_mem[crate::ix::U(((r).wrapping_add(6i32)) as usize)].set_gr(0.0f64);
                                            }
                                        } else {
                                            if (t > __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].int()) {
                                                {
                                                    __av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)].set_hh_b0(stretching);
                                                    if (__av_mem[crate::ix::U(((r).wrapping_add(6i32)) as usize)].int() == 0i32) {
                                                        __av_mem[crate::ix::U(((r).wrapping_add(6i32)) as usize)].set_gr(0.0f64);
                                                    } else {
                                                        { let __v1159 = ((((t).wrapping_sub(__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].int())) as f64) / ((__av_mem[crate::ix::U(((r).wrapping_add(6i32)) as usize)].int()) as f64)); __av_mem[crate::ix::U(((r).wrapping_add(6i32)) as usize)].set_gr(__v1159); }
                                                    }
                                                }
                                            } else {
                                                {
                                                    { let __v1160 = __av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)].hh_b0(); __av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)].set_hh_b1(__v1160); }
                                                    __av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)].set_hh_b0(shrinking);
                                                    if (__av_mem[crate::ix::U(((r).wrapping_add(4i32)) as usize)].int() == 0i32) {
                                                        __av_mem[crate::ix::U(((r).wrapping_add(6i32)) as usize)].set_gr(0.0f64);
                                                    } else {
                                                        if ((__av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)].hh_b1() == normal) && ((__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].int()).wrapping_sub(t) > __av_mem[crate::ix::U(((r).wrapping_add(4i32)) as usize)].int())) {
                                                            __av_mem[crate::ix::U(((r).wrapping_add(6i32)) as usize)].set_gr(1.0f64);
                                                        } else {
                                                            { let __v1161 = ((((__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].int()).wrapping_sub(t)) as f64) / ((__av_mem[crate::ix::U(((r).wrapping_add(4i32)) as usize)].int()) as f64)); __av_mem[crate::ix::U(((r).wrapping_add(6i32)) as usize)].set_gr(__v1161); }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                        __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].set_int(w);
                                        __av_mem[crate::ix::U((r) as usize)].set_hh_b0(hlist_node);
                                    }
                                } else {
                                    // §988
                                    {
                                        { let __v1162 = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int(); __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].set_int(__v1162); }
                                        if (t == __av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int()) {
                                            {
                                                __av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)].set_hh_b0(normal);
                                                __av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)].set_hh_b1(normal);
                                                __av_mem[crate::ix::U(((r).wrapping_add(6i32)) as usize)].set_gr(0.0f64);
                                            }
                                        } else {
                                            if (t > __av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int()) {
                                                {
                                                    __av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)].set_hh_b0(stretching);
                                                    if (__av_mem[crate::ix::U(((r).wrapping_add(6i32)) as usize)].int() == 0i32) {
                                                        __av_mem[crate::ix::U(((r).wrapping_add(6i32)) as usize)].set_gr(0.0f64);
                                                    } else {
                                                        { let __v1163 = ((((t).wrapping_sub(__av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int())) as f64) / ((__av_mem[crate::ix::U(((r).wrapping_add(6i32)) as usize)].int()) as f64)); __av_mem[crate::ix::U(((r).wrapping_add(6i32)) as usize)].set_gr(__v1163); }
                                                    }
                                                }
                                            } else {
                                                {
                                                    { let __v1164 = __av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)].hh_b0(); __av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)].set_hh_b1(__v1164); }
                                                    __av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)].set_hh_b0(shrinking);
                                                    if (__av_mem[crate::ix::U(((r).wrapping_add(4i32)) as usize)].int() == 0i32) {
                                                        __av_mem[crate::ix::U(((r).wrapping_add(6i32)) as usize)].set_gr(0.0f64);
                                                    } else {
                                                        if ((__av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)].hh_b1() == normal) && ((__av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int()).wrapping_sub(t) > __av_mem[crate::ix::U(((r).wrapping_add(4i32)) as usize)].int())) {
                                                            __av_mem[crate::ix::U(((r).wrapping_add(6i32)) as usize)].set_gr(1.0f64);
                                                        } else {
                                                            { let __v1165 = ((((__av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int()).wrapping_sub(t)) as f64) / ((__av_mem[crate::ix::U(((r).wrapping_add(4i32)) as usize)].int()) as f64)); __av_mem[crate::ix::U(((r).wrapping_add(6i32)) as usize)].set_gr(__v1165); }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                        __av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].set_int(w);
                                        __av_mem[crate::ix::U((r) as usize)].set_hh_b0(vlist_node);
                                    }
                                }
                                // §985
                                __av_mem[crate::ix::U(((r).wrapping_add(4i32)) as usize)].set_int(0i32);
                                if (u != hold_head) {
                                    {
                                        { let __v1166 = __av_mem[crate::ix::U((r) as usize)].hh_rh(); __av_mem[crate::ix::U((u) as usize)].set_hh_rh(__v1166); }
                                        { let __v1167 = __av_mem[crate::ix::U((hold_head) as usize)].hh_rh(); __av_mem[crate::ix::U((r) as usize)].set_hh_rh(__v1167); }
                                        r = u;
                                    }
                                }
                                // §984
                                r = __av_mem[crate::ix::U((__av_mem[crate::ix::U((r) as usize)].hh_rh()) as usize)].hh_rh();
                                s = __av_mem[crate::ix::U((__av_mem[crate::ix::U((s) as usize)].hh_rh()) as usize)].hh_rh();
                                if (r == null) { break; }
                            }
                        }
                    } else {
                        // §982
                        if (__av_mem[crate::ix::U((q) as usize)].hh_b0() == rule_node) {
                            // §983
                            {
                                if (__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int() == (1073741824i32).wrapping_neg()) {
                                    { let __v1168 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].int(); __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_int(__v1168); }
                                }
                                if (__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int() == (1073741824i32).wrapping_neg()) {
                                    { let __v1169 = __av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int(); __av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].set_int(__v1169); }
                                }
                                if (__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].int() == (1073741824i32).wrapping_neg()) {
                                    { let __v1170 = __av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].int(); __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].set_int(__v1170); }
                                }
                                if (o != 0i32) {
                                    {
                                        r = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                                        __av_mem[crate::ix::U((q) as usize)].set_hh_rh(null);
                                        q = self.hpack(q, 0i32, additional);
                                        __av_mem[crate::ix::U(((q).wrapping_add(4i32)) as usize)].set_int(o);
                                        __av_mem[crate::ix::U((q) as usize)].set_hh_rh(r);
                                        __av_mem[crate::ix::U((s) as usize)].set_hh_rh(q);
                                    }
                                }
                            }
                        }
                    }
                }
                // §982
                s = q;
                q = __av_mem[crate::ix::U((q) as usize)].hh_rh();
            }
        }
        // §977
        self.flush_node_list(p);
        self.pop_alignment();
        // §989
        aux_save = self.cur_list.aux_field;
        p = __av_mem[crate::ix::U((self.cur_list.head_field) as usize)].hh_rh();
        q = self.cur_list.tail_field;
        self.pop_nest();
        if (self.cur_list.mode_field == mmode) {
            // §1385
            {
                self.do_assignments();
                if (self.cur_cmd != math_shift) {
                    // §1386
                    {
                        {
                            self.dg_mark();
                            if (self.interaction == error_stop_mode) {
                            }
                            if self.file_line_error_style_p {
                                self.print_file_line();
                            } else {
                                self.print_nl(264i32);
                            }
                            self.print(1600i32);
                        }
                        {
                            self.help_ptr = 2i32;
                            self.help_line[crate::ix::U((1i32) as usize)] = 1318i32;
                            self.help_line[crate::ix::U((0i32) as usize)] = 1319i32;
                        }
                        self.back_error();
                    }
                } else {
                    // §1376
                    {
                        self.get_x_token();
                        if (self.cur_cmd != math_shift) {
                            {
                                {
                                    self.dg_mark();
                                    if (self.interaction == error_stop_mode) {
                                    }
                                    if self.file_line_error_style_p {
                                        self.print_file_line();
                                    } else {
                                        self.print_nl(264i32);
                                    }
                                    self.print(1596i32);
                                }
                                {
                                    self.help_ptr = 2i32;
                                    self.help_line[crate::ix::U((1i32) as usize)] = 1597i32;
                                    self.help_line[crate::ix::U((0i32) as usize)] = 1598i32;
                                }
                                self.back_error();
                            }
                        }
                    }
                }
                // §1385
                self.flush_node_list(self.cur_list.eTeX_aux_field);
                self.pop_nest();
                {
                    self.prev_tail = self.cur_list.tail_field;
                    { let __ix1171 = self.cur_list.tail_field; let __v1172 = self.new_penalty(__av_eqtb[crate::ix::U(((29288i32) - 1) as usize)].int()); __av_mem[crate::ix::U((__ix1171) as usize)].set_hh_rh(__v1172); }
                    self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                }
                {
                    self.prev_tail = self.cur_list.tail_field;
                    { let __ix1173 = self.cur_list.tail_field; let __v1174 = self.new_param_glue(above_display_skip_code); __av_mem[crate::ix::U((__ix1173) as usize)].set_hh_rh(__v1174); }
                    self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                }
                { let __ix1175 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1175) as usize)].set_hh_rh(p); }
                if (p != null) {
                    self.cur_list.tail_field = q;
                }
                {
                    self.prev_tail = self.cur_list.tail_field;
                    { let __ix1176 = self.cur_list.tail_field; let __v1177 = self.new_penalty(__av_eqtb[crate::ix::U(((29289i32) - 1) as usize)].int()); __av_mem[crate::ix::U((__ix1176) as usize)].set_hh_rh(__v1177); }
                    self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                }
                {
                    self.prev_tail = self.cur_list.tail_field;
                    { let __ix1178 = self.cur_list.tail_field; let __v1179 = self.new_param_glue(below_display_skip_code); __av_mem[crate::ix::U((__ix1178) as usize)].set_hh_rh(__v1179); }
                    self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                }
                self.cur_list.aux_field.set_int(aux_save.int());
                self.resume_after_display();
            }
        } else {
            // §989
            {
                self.cur_list.aux_field = aux_save;
                { let __ix1180 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1180) as usize)].set_hh_rh(p); }
                if (p != null) {
                    self.cur_list.tail_field = q;
                }
                if (self.cur_list.mode_field == vmode) {
                    self.build_page();
                }
            }
        }
    }

    /// The tricky part about alignments is getting the templates into the
    /// scanner at the right time, and recovering control when a row or column
    /// is finished.
    /// We usually begin a row after each \.{\\cr} has been sensed, unless that
    /// \.{\\cr} is followed by \.{\\noalign} or by the right brace that terminates
    /// the alignment. The `align_peek` routine is used to look ahead and do
    /// the right thing; it either gets a new row started, or gets a \.{\\noalign}
    /// started, or finishes off the alignment.
    /// @<Declare the procedure called `align_peek`
    // §962
    pub fn align_peek(&mut self) {
        'l_restart_b: loop {
            self.align_state = 1000000i32;
            loop {
                self.get_x_or_protected();
                if (self.cur_cmd != spacer) { break; }
            }
            if (self.cur_cmd == no_align) {
                {
                    self.scan_left_brace();
                    self.new_save_level(no_align_group);
                    if (self.cur_list.mode_field == (1i32).wrapping_neg()) {
                        self.normal_paragraph();
                    }
                }
            } else {
                if (self.cur_cmd == right_brace) {
                    self.fin_align();
                } else {
                    if ((self.cur_cmd == car_ret) && (self.cur_chr == cr_cr_code)) {
                        continue 'l_restart_b;
                    } else {
                        {
                            self.init_row();
                            self.init_col();
                        }
                    }
                }
            }
            break 'l_restart_b;
        }
    }

    /// @<Declare subprocedures for `line_break`
    // §1003
    pub fn finite_shrink(&mut self, mut p: halfword) -> halfword {
        let mut finite_shrink: halfword = 0;
        let mut q: halfword = 0; // §1003
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if self.no_shrink_error_yet {
            {
                self.no_shrink_error_yet = false;
                if (__av_eqtb[crate::ix::U(((29309i32) - 1) as usize)].int() > 0i32) {
                    self.end_diagnostic(true);
                }
                {
                    self.dg_mark();
                    if (self.interaction == error_stop_mode) {
                    }
                    if self.file_line_error_style_p {
                        self.print_file_line();
                    } else {
                        self.print_nl(264i32);
                    }
                    self.print(1340i32);
                }
                {
                    self.help_ptr = 5i32;
                    self.help_line[crate::ix::U((4i32) as usize)] = 1341i32;
                    self.help_line[crate::ix::U((3i32) as usize)] = 1342i32;
                    self.help_line[crate::ix::U((2i32) as usize)] = 1343i32;
                    self.help_line[crate::ix::U((1i32) as usize)] = 1344i32;
                    self.help_line[crate::ix::U((0i32) as usize)] = 1345i32;
                }
                self.error();
                if (__av_eqtb[crate::ix::U(((29309i32) - 1) as usize)].int() > 0i32) {
                    self.begin_diagnostic();
                }
            }
        }
        q = self.new_spec(p);
        __av_mem[crate::ix::U((q) as usize)].set_hh_b1(normal);
        self.delete_glue_ref(p);
        finite_shrink = q;
        finite_shrink
    }

    /// The heart of the line-breaking procedure is ``try_break`', a subroutine
    /// that tests if the current breakpoint `cur_p` is feasible, by running
    /// through the active list to see what lines of text can be made from active
    /// nodes to~`cur_p`.  If feasible breaks are possible, new break nodes are
    /// created.  If `cur_p` is too far from an active node, that node is
    /// deactivated.
    /// The parameter `pi` to `try_break` is the penalty associated
    /// with a break at `cur_p`; we have `pi=eject_penalty` if the break is forced,
    /// and `pi=inf_penalty` if the break is illegal.
    /// The other parameter, `break_type`, is set to `hyphenated` or `unhyphenated`,
    /// depending on whether or not the current break is at a `disc_node`. The
    /// end of a paragraph is also regarded as ``hyphenated`'; this case is
    /// distinguishable by the condition `cur_p=null`.
    // §1006
    pub fn push_node(&mut self, mut p: halfword) {
        if (self.hlist_stack_level > max_hlist_stack) {
            self.pdf_error(1346i32, 1347i32);
        }
        self.hlist_stack[crate::ix::U((self.hlist_stack_level) as usize)] = p;
        self.hlist_stack_level = (self.hlist_stack_level).wrapping_add(1i32);
    }

    /// The heart of the line-breaking procedure is ``try_break`', a subroutine
    /// that tests if the current breakpoint `cur_p` is feasible, by running
    /// through the active list to see what lines of text can be made from active
    /// nodes to~`cur_p`.  If feasible breaks are possible, new break nodes are
    /// created.  If `cur_p` is too far from an active node, that node is
    /// deactivated.
    /// The parameter `pi` to `try_break` is the penalty associated
    /// with a break at `cur_p`; we have `pi=eject_penalty` if the break is forced,
    /// and `pi=inf_penalty` if the break is illegal.
    /// The other parameter, `break_type`, is set to `hyphenated` or `unhyphenated`,
    /// depending on whether or not the current break is at a `disc_node`. The
    /// end of a paragraph is also regarded as ``hyphenated`'; this case is
    /// distinguishable by the condition `cur_p=null`.
    // §1006
    pub fn pop_node(&mut self) -> halfword {
        let mut pop_node: halfword = 0;
        self.hlist_stack_level = (self.hlist_stack_level).wrapping_sub(1i32);
        if (self.hlist_stack_level < 0i32) {
            self.pdf_error(1348i32, 1349i32);
        }
        pop_node = (*self.hlist_stack.at::<513>(crate::ix::U((self.hlist_stack_level) as usize)));
        pop_node
    }

    /// The heart of the line-breaking procedure is ``try_break`', a subroutine
    /// that tests if the current breakpoint `cur_p` is feasible, by running
    /// through the active list to see what lines of text can be made from active
    /// nodes to~`cur_p`.  If feasible breaks are possible, new break nodes are
    /// created.  If `cur_p` is too far from an active node, that node is
    /// deactivated.
    /// The parameter `pi` to `try_break` is the penalty associated
    /// with a break at `cur_p`; we have `pi=eject_penalty` if the break is forced,
    /// and `pi=inf_penalty` if the break is illegal.
    /// The other parameter, `break_type`, is set to `hyphenated` or `unhyphenated`,
    /// depending on whether or not the current break is at a `disc_node`. The
    /// end of a paragraph is also regarded as ``hyphenated`'; this case is
    /// distinguishable by the condition `cur_p=null`.
    // §1006
    pub fn find_protchar_left(&mut self, mut l: halfword, mut d: bool) -> halfword {
        let mut find_protchar_left: halfword = 0;
        let mut t: halfword = 0; // §1006
        let mut run: bool = false; // §1006
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if ((((((__av_mem[crate::ix::U((l) as usize)].hh_rh() != null) && (__av_mem[crate::ix::U((l) as usize)].hh_b0() == hlist_node)) && (__av_mem[crate::ix::U(((l).wrapping_add(1i32)) as usize)].int() == 0i32)) && (__av_mem[crate::ix::U(((l).wrapping_add(3i32)) as usize)].int() == 0i32)) && (__av_mem[crate::ix::U(((l).wrapping_add(2i32)) as usize)].int() == 0i32)) && (__av_mem[crate::ix::U(((l).wrapping_add(5i32)) as usize)].hh_rh() == null)) {
            l = __av_mem[crate::ix::U((l) as usize)].hh_rh();
        } else {
            if d {
                while ((__av_mem[crate::ix::U((l) as usize)].hh_rh() != null) && (!((l >= self.hi_mem_min) || (__av_mem[crate::ix::U((l) as usize)].hh_b0() < math_node)))) {
                    l = __av_mem[crate::ix::U((l) as usize)].hh_rh();
                }
            }
        }
        self.hlist_stack_level = 0i32;
        run = true;
        loop {
            t = l;
            while ((run && (__av_mem[crate::ix::U((l) as usize)].hh_b0() == hlist_node)) && (__av_mem[crate::ix::U(((l).wrapping_add(5i32)) as usize)].hh_rh() != null)) {
                {
                    self.push_node(l);
                    l = __av_mem[crate::ix::U(((l).wrapping_add(5i32)) as usize)].hh_rh();
                }
            }
            while (run && ((!(l >= self.hi_mem_min)) && ((((((((((__av_mem[crate::ix::U((l) as usize)].hh_b0() == ins_node) || (__av_mem[crate::ix::U((l) as usize)].hh_b0() == mark_node)) || (__av_mem[crate::ix::U((l) as usize)].hh_b0() == adjust_node)) || (__av_mem[crate::ix::U((l) as usize)].hh_b0() == penalty_node)) || (((__av_mem[crate::ix::U((l) as usize)].hh_b0() == whatsit_node) && (__av_mem[crate::ix::U((l) as usize)].hh_b1() != pdf_refximage_node)) && (__av_mem[crate::ix::U((l) as usize)].hh_b1() != pdf_refxform_node))) || ((((__av_mem[crate::ix::U((l) as usize)].hh_b0() == disc_node) && (__av_mem[crate::ix::U(((l).wrapping_add(1i32)) as usize)].hh_lh() == null)) && (__av_mem[crate::ix::U(((l).wrapping_add(1i32)) as usize)].hh_rh() == null)) && (__av_mem[crate::ix::U((l) as usize)].hh_b1() == 0i32))) || ((__av_mem[crate::ix::U((l) as usize)].hh_b0() == math_node) && (__av_mem[crate::ix::U(((l).wrapping_add(1i32)) as usize)].int() == 0i32))) || ((__av_mem[crate::ix::U((l) as usize)].hh_b0() == kern_node) && (((__av_mem[crate::ix::U(((l).wrapping_add(1i32)) as usize)].int() == 0i32) || (__av_mem[crate::ix::U((l) as usize)].hh_b1() == normal)) || (__av_mem[crate::ix::U((l) as usize)].hh_b1() == auto_kern)))) || ((__av_mem[crate::ix::U((l) as usize)].hh_b0() == glue_node) && (__av_mem[crate::ix::U(((l).wrapping_add(1i32)) as usize)].hh_lh() == zero_glue))) || (((((__av_mem[crate::ix::U((l) as usize)].hh_b0() == hlist_node) && (__av_mem[crate::ix::U(((l).wrapping_add(1i32)) as usize)].int() == 0i32)) && (__av_mem[crate::ix::U(((l).wrapping_add(3i32)) as usize)].int() == 0i32)) && (__av_mem[crate::ix::U(((l).wrapping_add(2i32)) as usize)].int() == 0i32)) && (__av_mem[crate::ix::U(((l).wrapping_add(5i32)) as usize)].hh_rh() == null))))) {
                {
                    while ((__av_mem[crate::ix::U((l) as usize)].hh_rh() == null) && (self.hlist_stack_level > 0i32)) {
                        {
                            l = self.pop_node();
                        }
                    }
                    if (__av_mem[crate::ix::U((l) as usize)].hh_rh() != null) {
                        l = __av_mem[crate::ix::U((l) as usize)].hh_rh();
                    } else {
                        if (self.hlist_stack_level == 0i32) {
                            run = false;
                        }
                    }
                }
            }
            if (t == l) { break; }
        }
        find_protchar_left = l;
        find_protchar_left
    }

    /// The heart of the line-breaking procedure is ``try_break`', a subroutine
    /// that tests if the current breakpoint `cur_p` is feasible, by running
    /// through the active list to see what lines of text can be made from active
    /// nodes to~`cur_p`.  If feasible breaks are possible, new break nodes are
    /// created.  If `cur_p` is too far from an active node, that node is
    /// deactivated.
    /// The parameter `pi` to `try_break` is the penalty associated
    /// with a break at `cur_p`; we have `pi=eject_penalty` if the break is forced,
    /// and `pi=inf_penalty` if the break is illegal.
    /// The other parameter, `break_type`, is set to `hyphenated` or `unhyphenated`,
    /// depending on whether or not the current break is at a `disc_node`. The
    /// end of a paragraph is also regarded as ``hyphenated`'; this case is
    /// distinguishable by the condition `cur_p=null`.
    // §1006
    pub fn find_protchar_right(&mut self, mut l: halfword, mut r: halfword) -> halfword {
        let mut find_protchar_right: halfword = 0;
        let mut t: halfword = 0; // §1006
        let mut run: bool = false; // §1006
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        find_protchar_right = null;
        if (r == null) {
            return find_protchar_right;
        }
        self.hlist_stack_level = 0i32;
        run = true;
        loop {
            t = r;
            while ((run && (__av_mem[crate::ix::U((r) as usize)].hh_b0() == hlist_node)) && (__av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)].hh_rh() != null)) {
                {
                    self.push_node(l);
                    self.push_node(r);
                    l = __av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)].hh_rh();
                    r = l;
                    while (__av_mem[crate::ix::U((r) as usize)].hh_rh() != null) {
                        r = __av_mem[crate::ix::U((r) as usize)].hh_rh();
                    }
                }
            }
            while (run && ((!(r >= self.hi_mem_min)) && ((((((((((__av_mem[crate::ix::U((r) as usize)].hh_b0() == ins_node) || (__av_mem[crate::ix::U((r) as usize)].hh_b0() == mark_node)) || (__av_mem[crate::ix::U((r) as usize)].hh_b0() == adjust_node)) || (__av_mem[crate::ix::U((r) as usize)].hh_b0() == penalty_node)) || (((__av_mem[crate::ix::U((r) as usize)].hh_b0() == whatsit_node) && (__av_mem[crate::ix::U((r) as usize)].hh_b1() != pdf_refximage_node)) && (__av_mem[crate::ix::U((r) as usize)].hh_b1() != pdf_refxform_node))) || ((((__av_mem[crate::ix::U((r) as usize)].hh_b0() == disc_node) && (__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].hh_lh() == null)) && (__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].hh_rh() == null)) && (__av_mem[crate::ix::U((r) as usize)].hh_b1() == 0i32))) || ((__av_mem[crate::ix::U((r) as usize)].hh_b0() == math_node) && (__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].int() == 0i32))) || ((__av_mem[crate::ix::U((r) as usize)].hh_b0() == kern_node) && (((__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].int() == 0i32) || (__av_mem[crate::ix::U((r) as usize)].hh_b1() == normal)) || (__av_mem[crate::ix::U((r) as usize)].hh_b1() == auto_kern)))) || ((__av_mem[crate::ix::U((r) as usize)].hh_b0() == glue_node) && (__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].hh_lh() == zero_glue))) || (((((__av_mem[crate::ix::U((r) as usize)].hh_b0() == hlist_node) && (__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].int() == 0i32)) && (__av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int() == 0i32)) && (__av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].int() == 0i32)) && (__av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)].hh_rh() == null))))) {
                {
                    while ((r == l) && (self.hlist_stack_level > 0i32)) {
                        {
                            r = self.pop_node();
                            l = self.pop_node();
                        }
                    }
                    if ((r != l) && (r != null)) {
                        r = self.prev_rightmost(l, r);
                    } else {
                        if ((r == l) && (self.hlist_stack_level == 0i32)) {
                            run = false;
                        }
                    }
                }
            }
            if (t == r) { break; }
        }
        find_protchar_right = r;
        find_protchar_right
    }

    /// The heart of the line-breaking procedure is ``try_break`', a subroutine
    /// that tests if the current breakpoint `cur_p` is feasible, by running
    /// through the active list to see what lines of text can be made from active
    /// nodes to~`cur_p`.  If feasible breaks are possible, new break nodes are
    /// created.  If `cur_p` is too far from an active node, that node is
    /// deactivated.
    /// The parameter `pi` to `try_break` is the penalty associated
    /// with a break at `cur_p`; we have `pi=eject_penalty` if the break is forced,
    /// and `pi=inf_penalty` if the break is illegal.
    /// The other parameter, `break_type`, is set to `hyphenated` or `unhyphenated`,
    /// depending on whether or not the current break is at a `disc_node`. The
    /// end of a paragraph is also regarded as ``hyphenated`'; this case is
    /// distinguishable by the condition `cur_p=null`.
    // §1006
    pub fn total_pw(&mut self, mut q: halfword, mut p: halfword) -> scaled {
        let mut total_pw: scaled = 0;
        let mut l: halfword = 0; // §1006
        let mut r: halfword = 0; // §1006
        let mut n: i32 = 0; // §1006
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_done_f: {
            if (__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_rh() == null) {
                l = self.first_p;
            } else {
                l = __av_mem[crate::ix::U(((__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_rh()).wrapping_add(1i32)) as usize)].hh_rh();
            }
            r = self.prev_rightmost(self.prev_p, p);
            if (((p != null) && (__av_mem[crate::ix::U((p) as usize)].hh_b0() == disc_node)) && (__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_lh() != null)) {
                {
                    r = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_lh();
                    while (__av_mem[crate::ix::U((r) as usize)].hh_rh() != null) {
                        r = __av_mem[crate::ix::U((r) as usize)].hh_rh();
                    }
                }
            } else {
                r = self.find_protchar_right(l, r);
            }
            if ((l != null) && (__av_mem[crate::ix::U((l) as usize)].hh_b0() == disc_node)) {
                {
                    if (__av_mem[crate::ix::U(((l).wrapping_add(1i32)) as usize)].hh_rh() != null) {
                        {
                            l = __av_mem[crate::ix::U(((l).wrapping_add(1i32)) as usize)].hh_rh();
                            break 'l_done_f;
                        }
                    } else {
                        {
                            n = __av_mem[crate::ix::U((l) as usize)].hh_b1();
                            l = __av_mem[crate::ix::U((l) as usize)].hh_rh();
                            while (n > 0i32) {
                                {
                                    if (__av_mem[crate::ix::U((l) as usize)].hh_rh() != null) {
                                        l = __av_mem[crate::ix::U((l) as usize)].hh_rh();
                                    }
                                    n = (n).wrapping_sub(1i32);
                                }
                            }
                        }
                    }
                }
            }
            l = self.find_protchar_left(l, true);
        }
        total_pw = (self.char_pw(l, left_side)).wrapping_add(self.char_pw(r, right_side));
        total_pw
    }

    /// The heart of the line-breaking procedure is ``try_break`', a subroutine
    /// that tests if the current breakpoint `cur_p` is feasible, by running
    /// through the active list to see what lines of text can be made from active
    /// nodes to~`cur_p`.  If feasible breaks are possible, new break nodes are
    /// created.  If `cur_p` is too far from an active node, that node is
    /// deactivated.
    /// The parameter `pi` to `try_break` is the penalty associated
    /// with a break at `cur_p`; we have `pi=eject_penalty` if the break is forced,
    /// and `pi=inf_penalty` if the break is illegal.
    /// The other parameter, `break_type`, is set to `hyphenated` or `unhyphenated`,
    /// depending on whether or not the current break is at a `disc_node`. The
    /// end of a paragraph is also regarded as ``hyphenated`'; this case is
    /// distinguishable by the condition `cur_p=null`.
    // §1006
    pub fn try_break(&mut self, mut pi: i32, mut break_type: small_number) {
        let mut r: halfword = 0; // §1006
        let mut margin_kern_stretch: scaled = 0; // §1006
        let mut margin_kern_shrink: scaled = 0; // §1006
        let mut lp: halfword = 0; // §1006
        let mut rp: halfword = 0; // §1006
        let mut cp: halfword = 0; // §1006
        let mut prev_r: halfword = 0; // §1006
        let mut old_l: halfword = 0; // §1006
        let mut no_break_yet: bool = false; // §1006
        let mut prev_prev_r: halfword = 0; // §1007
        let mut s: halfword = 0; // §1007
        let mut q: halfword = 0; // §1007
        let mut v: halfword = 0; // §1007
        let mut t: i32 = 0; // §1007
        let mut f: internal_font_number = 0; // §1007
        let mut l: halfword = 0; // §1007
        let mut node_r_stays_active: bool = false; // §1007
        let mut line_width: scaled = 0; // §1007
        let mut fit_class: i32 = 0; // §1007
        let mut b: halfword = 0; // §1007
        let mut d: i32 = 0; // §1007
        let mut artificial_demerits: bool = false; // §1007
        let mut save_link: halfword = 0; // §1007
        let mut shortfall: scaled = 0; // §1007
        let mut g: scaled = 0; // §1845
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            // §1008
            if ((((pi) as i64).abs()) >= ((inf_penalty) as i64)) {
                if (pi > 0i32) {
                    break 'l_exit_f;
                } else {
                    pi = (10000i32).wrapping_neg();
                }
            }
            // §1006
            no_break_yet = true;
            prev_r = active;
            old_l = 0i32;
            { let __v1181 = (*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize))); self.cur_active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1181; }
            { let __v1182 = (*self.active_width.at::<8>(crate::ix::U(((2i32) - 1) as usize))); self.cur_active_width[crate::ix::U(((2i32) - 1) as usize)] = __v1182; }
            { let __v1183 = (*self.active_width.at::<8>(crate::ix::U(((3i32) - 1) as usize))); self.cur_active_width[crate::ix::U(((3i32) - 1) as usize)] = __v1183; }
            { let __v1184 = (*self.active_width.at::<8>(crate::ix::U(((4i32) - 1) as usize))); self.cur_active_width[crate::ix::U(((4i32) - 1) as usize)] = __v1184; }
            { let __v1185 = (*self.active_width.at::<8>(crate::ix::U(((5i32) - 1) as usize))); self.cur_active_width[crate::ix::U(((5i32) - 1) as usize)] = __v1185; }
            { let __v1186 = (*self.active_width.at::<8>(crate::ix::U(((6i32) - 1) as usize))); self.cur_active_width[crate::ix::U(((6i32) - 1) as usize)] = __v1186; }
            if (__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) {
                {
                    { let __v1187 = (*self.active_width.at::<8>(crate::ix::U(((7i32) - 1) as usize))); self.cur_active_width[crate::ix::U(((7i32) - 1) as usize)] = __v1187; }
                    { let __v1188 = (*self.active_width.at::<8>(crate::ix::U(((8i32) - 1) as usize))); self.cur_active_width[crate::ix::U(((8i32) - 1) as usize)] = __v1188; }
                }
            }
            while true {
                {
                    'l_continue_b: loop {
                        r = __av_mem[crate::ix::U((prev_r) as usize)].hh_rh();
                        // §1009
                        if (__av_mem[crate::ix::U((r) as usize)].hh_b0() == delta_node) {
                            {
                                { let __v1189 = ((*self.cur_active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1189; }
                                { let __v1190 = ((*self.cur_active_width.at::<8>(crate::ix::U(((2i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((2i32) - 1) as usize)] = __v1190; }
                                { let __v1191 = ((*self.cur_active_width.at::<8>(crate::ix::U(((3i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((3i32) - 1) as usize)] = __v1191; }
                                { let __v1192 = ((*self.cur_active_width.at::<8>(crate::ix::U(((4i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(4i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((4i32) - 1) as usize)] = __v1192; }
                                { let __v1193 = ((*self.cur_active_width.at::<8>(crate::ix::U(((5i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((5i32) - 1) as usize)] = __v1193; }
                                { let __v1194 = ((*self.cur_active_width.at::<8>(crate::ix::U(((6i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(6i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((6i32) - 1) as usize)] = __v1194; }
                                if (__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) {
                                    {
                                        { let __v1195 = ((*self.cur_active_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(7i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((7i32) - 1) as usize)] = __v1195; }
                                        { let __v1196 = ((*self.cur_active_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(8i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((8i32) - 1) as usize)] = __v1196; }
                                    }
                                }
                                prev_prev_r = prev_r;
                                prev_r = r;
                                continue 'l_continue_b;
                            }
                        }
                        // §1012
                        {
                            l = __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].hh_lh();
                            if (l > old_l) {
                                {
                                    if ((self.minimum_demerits < awful_bad) && ((old_l != self.easy_line) || (r == last_active))) {
                                        // §1013
                                        {
                                            if no_break_yet {
                                                // §1014
                                                {
                                                    'l_done_f: {
                                                        no_break_yet = false;
                                                        { let __v1197 = (*self.background.at::<8>(crate::ix::U(((1i32) - 1) as usize))); self.break_width[crate::ix::U(((1i32) - 1) as usize)] = __v1197; }
                                                        { let __v1198 = (*self.background.at::<8>(crate::ix::U(((2i32) - 1) as usize))); self.break_width[crate::ix::U(((2i32) - 1) as usize)] = __v1198; }
                                                        { let __v1199 = (*self.background.at::<8>(crate::ix::U(((3i32) - 1) as usize))); self.break_width[crate::ix::U(((3i32) - 1) as usize)] = __v1199; }
                                                        { let __v1200 = (*self.background.at::<8>(crate::ix::U(((4i32) - 1) as usize))); self.break_width[crate::ix::U(((4i32) - 1) as usize)] = __v1200; }
                                                        { let __v1201 = (*self.background.at::<8>(crate::ix::U(((5i32) - 1) as usize))); self.break_width[crate::ix::U(((5i32) - 1) as usize)] = __v1201; }
                                                        { let __v1202 = (*self.background.at::<8>(crate::ix::U(((6i32) - 1) as usize))); self.break_width[crate::ix::U(((6i32) - 1) as usize)] = __v1202; }
                                                        if (__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) {
                                                            {
                                                                { let __v1203 = (*self.background.at::<8>(crate::ix::U(((7i32) - 1) as usize))); self.break_width[crate::ix::U(((7i32) - 1) as usize)] = __v1203; }
                                                                { let __v1204 = (*self.background.at::<8>(crate::ix::U(((8i32) - 1) as usize))); self.break_width[crate::ix::U(((8i32) - 1) as usize)] = __v1204; }
                                                            }
                                                        }
                                                        s = self.cur_p;
                                                        if (break_type > unhyphenated) {
                                                            if (self.cur_p != null) {
                                                                // §1017
                                                                {
                                                                    t = __av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1();
                                                                    v = self.cur_p;
                                                                    s = __av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_rh();
                                                                    while (t > 0i32) {
                                                                        {
                                                                            t = (t).wrapping_sub(1i32);
                                                                            v = __av_mem[crate::ix::U((v) as usize)].hh_rh();
                                                                            // §1018
                                                                            if (v >= self.hi_mem_min) {
                                                                                {
                                                                                    f = __av_mem[crate::ix::U((v) as usize)].hh_b0();
                                                                                    { let __v1205 = ((*self.break_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_sub({ let __s1207 = (((*self.width_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add({ let __s1206 = (((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(self.effective_char(true, f, __av_mem[crate::ix::U((v) as usize)].hh_b1()))) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1206))) }.qqqq_b0())) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1207))) }.int()); self.break_width[crate::ix::U(((1i32) - 1) as usize)] = __v1205; }
                                                                                    if ((__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) && self.check_expand_pars(f)) {
                                                                                        {
                                                                                            self.prev_char_p = v;
                                                                                            { let __v1208 = ((*self.break_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_sub(self.char_stretch(f, __av_mem[crate::ix::U((v) as usize)].hh_b1())); self.break_width[crate::ix::U(((7i32) - 1) as usize)] = __v1208; }
                                                                                            { let __v1209 = ((*self.break_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_sub(self.char_shrink(f, __av_mem[crate::ix::U((v) as usize)].hh_b1())); self.break_width[crate::ix::U(((8i32) - 1) as usize)] = __v1209; }
                                                                                        }
                                                                                    }
                                                                                }
                                                                            } else {
                                                                                match __av_mem[crate::ix::U((v) as usize)].hh_b0() {
                                                                                    ligature_node => {
                                                                                        {
                                                                                            f = __av_mem[crate::ix::U(((v).wrapping_add(1i32)) as usize)].hh_b0();
                                                                                            { let __v1210 = ((*self.break_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_sub({ let __s1212 = (((*self.width_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add({ let __s1211 = (((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(self.effective_char(true, f, __av_mem[crate::ix::U(((v).wrapping_add(1i32)) as usize)].hh_b1()))) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1211))) }.qqqq_b0())) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1212))) }.int()); self.break_width[crate::ix::U(((1i32) - 1) as usize)] = __v1210; }
                                                                                            if ((__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) && self.check_expand_pars(f)) {
                                                                                                {
                                                                                                    self.prev_char_p = v;
                                                                                                    { let __v1213 = ((*self.break_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_sub(self.char_stretch(f, __av_mem[crate::ix::U(((v).wrapping_add(1i32)) as usize)].hh_b1())); self.break_width[crate::ix::U(((7i32) - 1) as usize)] = __v1213; }
                                                                                                    { let __v1214 = ((*self.break_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_sub(self.char_shrink(f, __av_mem[crate::ix::U(((v).wrapping_add(1i32)) as usize)].hh_b1())); self.break_width[crate::ix::U(((8i32) - 1) as usize)] = __v1214; }
                                                                                                }
                                                                                            }
                                                                                        }
                                                                                    }
                                                                                    hlist_node | vlist_node | rule_node | kern_node => {
                                                                                        {
                                                                                            { let __v1215 = ((*self.break_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_sub(__av_mem[crate::ix::U(((v).wrapping_add(1i32)) as usize)].int()); self.break_width[crate::ix::U(((1i32) - 1) as usize)] = __v1215; }
                                                                                            if (((__av_mem[crate::ix::U((v) as usize)].hh_b0() == kern_node) && (__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32)) && (__av_mem[crate::ix::U((v) as usize)].hh_b1() == normal)) {
                                                                                                {
                                                                                                    { let __v1216 = ((*self.break_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_sub(self.kern_stretch(v)); self.break_width[crate::ix::U(((7i32) - 1) as usize)] = __v1216; }
                                                                                                    { let __v1217 = ((*self.break_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_sub(self.kern_shrink(v)); self.break_width[crate::ix::U(((8i32) - 1) as usize)] = __v1217; }
                                                                                                }
                                                                                            }
                                                                                        }
                                                                                    }
                                                                                    _ => {
                                                                                        self.confusion(1350i32);
                                                                                    }
                                                                                }
                                                                            }
                                                                        }
                                                                    }
                                                                    // §1017
                                                                    while (s != null) {
                                                                        {
                                                                            // §1019
                                                                            if (s >= self.hi_mem_min) {
                                                                                {
                                                                                    f = __av_mem[crate::ix::U((s) as usize)].hh_b0();
                                                                                    { let __v1218 = ((*self.break_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add({ let __s1220 = (((*self.width_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add({ let __s1219 = (((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(self.effective_char(true, f, __av_mem[crate::ix::U((s) as usize)].hh_b1()))) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1219))) }.qqqq_b0())) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1220))) }.int()); self.break_width[crate::ix::U(((1i32) - 1) as usize)] = __v1218; }
                                                                                    if ((__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) && self.check_expand_pars(f)) {
                                                                                        {
                                                                                            self.prev_char_p = s;
                                                                                            { let __v1221 = ((*self.break_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_add(self.char_stretch(f, __av_mem[crate::ix::U((s) as usize)].hh_b1())); self.break_width[crate::ix::U(((7i32) - 1) as usize)] = __v1221; }
                                                                                            { let __v1222 = ((*self.break_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_add(self.char_shrink(f, __av_mem[crate::ix::U((s) as usize)].hh_b1())); self.break_width[crate::ix::U(((8i32) - 1) as usize)] = __v1222; }
                                                                                        }
                                                                                    }
                                                                                }
                                                                            } else {
                                                                                match __av_mem[crate::ix::U((s) as usize)].hh_b0() {
                                                                                    ligature_node => {
                                                                                        {
                                                                                            f = __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_b0();
                                                                                            { let __v1223 = ((*self.break_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add({ let __s1225 = (((*self.width_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add({ let __s1224 = (((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(self.effective_char(true, f, __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_b1()))) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1224))) }.qqqq_b0())) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1225))) }.int()); self.break_width[crate::ix::U(((1i32) - 1) as usize)] = __v1223; }
                                                                                            if ((__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) && self.check_expand_pars(f)) {
                                                                                                {
                                                                                                    self.prev_char_p = s;
                                                                                                    { let __v1226 = ((*self.break_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_add(self.char_stretch(f, __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_b1())); self.break_width[crate::ix::U(((7i32) - 1) as usize)] = __v1226; }
                                                                                                    { let __v1227 = ((*self.break_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_add(self.char_shrink(f, __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_b1())); self.break_width[crate::ix::U(((8i32) - 1) as usize)] = __v1227; }
                                                                                                }
                                                                                            }
                                                                                        }
                                                                                    }
                                                                                    hlist_node | vlist_node | rule_node | kern_node => {
                                                                                        {
                                                                                            { let __v1228 = ((*self.break_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].int()); self.break_width[crate::ix::U(((1i32) - 1) as usize)] = __v1228; }
                                                                                            if (((__av_mem[crate::ix::U((s) as usize)].hh_b0() == kern_node) && (__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32)) && (__av_mem[crate::ix::U((s) as usize)].hh_b1() == normal)) {
                                                                                                {
                                                                                                    { let __v1229 = ((*self.break_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_add(self.kern_stretch(s)); self.break_width[crate::ix::U(((7i32) - 1) as usize)] = __v1229; }
                                                                                                    { let __v1230 = ((*self.break_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_add(self.kern_shrink(s)); self.break_width[crate::ix::U(((8i32) - 1) as usize)] = __v1230; }
                                                                                                }
                                                                                            }
                                                                                        }
                                                                                    }
                                                                                    _ => {
                                                                                        self.confusion(1351i32);
                                                                                    }
                                                                                }
                                                                            }
                                                                            // §1017
                                                                            s = __av_mem[crate::ix::U((s) as usize)].hh_rh();
                                                                        }
                                                                    }
                                                                    { let __v1231 = ((*self.break_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add((*self.disc_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))); self.break_width[crate::ix::U(((1i32) - 1) as usize)] = __v1231; }
                                                                    if (__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) {
                                                                        {
                                                                            { let __v1232 = ((*self.break_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_add((*self.disc_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))); self.break_width[crate::ix::U(((7i32) - 1) as usize)] = __v1232; }
                                                                            { let __v1233 = ((*self.break_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_add((*self.disc_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))); self.break_width[crate::ix::U(((8i32) - 1) as usize)] = __v1233; }
                                                                        }
                                                                    }
                                                                    if (__av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_rh() == null) {
                                                                        s = __av_mem[crate::ix::U((v) as usize)].hh_rh();
                                                                    }
                                                                }
                                                            }
                                                        }
                                                        // §1014
                                                        while (s != null) {
                                                            {
                                                                if (s >= self.hi_mem_min) {
                                                                    break 'l_done_f;
                                                                }
                                                                match __av_mem[crate::ix::U((s) as usize)].hh_b0() {
                                                                    glue_node => {
                                                                        // §1015
                                                                        {
                                                                            v = __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_lh();
                                                                            { let __v1234 = ((*self.break_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_sub(__av_mem[crate::ix::U(((v).wrapping_add(1i32)) as usize)].int()); self.break_width[crate::ix::U(((1i32) - 1) as usize)] = __v1234; }
                                                                            { let __ix1235 = (2i32).wrapping_add(__av_mem[crate::ix::U((v) as usize)].hh_b0()); let __v1236 = ((*self.break_width.at::<8>(crate::ix::U((((2i32).wrapping_add(__av_mem[crate::ix::U((v) as usize)].hh_b0())) - 1) as usize)))).wrapping_sub(__av_mem[crate::ix::U(((v).wrapping_add(2i32)) as usize)].int()); self.break_width[crate::ix::U(((__ix1235) - 1) as usize)] = __v1236; }
                                                                            { let __v1237 = ((*self.break_width.at::<8>(crate::ix::U(((6i32) - 1) as usize)))).wrapping_sub(__av_mem[crate::ix::U(((v).wrapping_add(3i32)) as usize)].int()); self.break_width[crate::ix::U(((6i32) - 1) as usize)] = __v1237; }
                                                                        }
                                                                    }
                                                                    penalty_node => {
                                                                        // §1014
                                                                    }
                                                                    math_node => {
                                                                        { let __v1238 = ((*self.break_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_sub(__av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].int()); self.break_width[crate::ix::U(((1i32) - 1) as usize)] = __v1238; }
                                                                    }
                                                                    kern_node => {
                                                                        if (__av_mem[crate::ix::U((s) as usize)].hh_b1() != explicit) {
                                                                            break 'l_done_f;
                                                                        } else {
                                                                            { let __v1239 = ((*self.break_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_sub(__av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].int()); self.break_width[crate::ix::U(((1i32) - 1) as usize)] = __v1239; }
                                                                        }
                                                                    }
                                                                    _ => {
                                                                        break 'l_done_f;
                                                                    }
                                                                }
                                                                s = __av_mem[crate::ix::U((s) as usize)].hh_rh();
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                            // §1020
                                            if (__av_mem[crate::ix::U((prev_r) as usize)].hh_b0() == delta_node) {
                                                {
                                                    { let __v1240 = ((__av_mem[crate::ix::U(((prev_r).wrapping_add(1i32)) as usize)].int()).wrapping_sub((*self.cur_active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize))))).wrapping_add((*self.break_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))); __av_mem[crate::ix::U(((prev_r).wrapping_add(1i32)) as usize)].set_int(__v1240); }
                                                    { let __v1241 = ((__av_mem[crate::ix::U(((prev_r).wrapping_add(2i32)) as usize)].int()).wrapping_sub((*self.cur_active_width.at::<8>(crate::ix::U(((2i32) - 1) as usize))))).wrapping_add((*self.break_width.at::<8>(crate::ix::U(((2i32) - 1) as usize)))); __av_mem[crate::ix::U(((prev_r).wrapping_add(2i32)) as usize)].set_int(__v1241); }
                                                    { let __v1242 = ((__av_mem[crate::ix::U(((prev_r).wrapping_add(3i32)) as usize)].int()).wrapping_sub((*self.cur_active_width.at::<8>(crate::ix::U(((3i32) - 1) as usize))))).wrapping_add((*self.break_width.at::<8>(crate::ix::U(((3i32) - 1) as usize)))); __av_mem[crate::ix::U(((prev_r).wrapping_add(3i32)) as usize)].set_int(__v1242); }
                                                    { let __v1243 = ((__av_mem[crate::ix::U(((prev_r).wrapping_add(4i32)) as usize)].int()).wrapping_sub((*self.cur_active_width.at::<8>(crate::ix::U(((4i32) - 1) as usize))))).wrapping_add((*self.break_width.at::<8>(crate::ix::U(((4i32) - 1) as usize)))); __av_mem[crate::ix::U(((prev_r).wrapping_add(4i32)) as usize)].set_int(__v1243); }
                                                    { let __v1244 = ((__av_mem[crate::ix::U(((prev_r).wrapping_add(5i32)) as usize)].int()).wrapping_sub((*self.cur_active_width.at::<8>(crate::ix::U(((5i32) - 1) as usize))))).wrapping_add((*self.break_width.at::<8>(crate::ix::U(((5i32) - 1) as usize)))); __av_mem[crate::ix::U(((prev_r).wrapping_add(5i32)) as usize)].set_int(__v1244); }
                                                    { let __v1245 = ((__av_mem[crate::ix::U(((prev_r).wrapping_add(6i32)) as usize)].int()).wrapping_sub((*self.cur_active_width.at::<8>(crate::ix::U(((6i32) - 1) as usize))))).wrapping_add((*self.break_width.at::<8>(crate::ix::U(((6i32) - 1) as usize)))); __av_mem[crate::ix::U(((prev_r).wrapping_add(6i32)) as usize)].set_int(__v1245); }
                                                    if (__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) {
                                                        {
                                                            { let __v1246 = ((__av_mem[crate::ix::U(((prev_r).wrapping_add(7i32)) as usize)].int()).wrapping_sub((*self.cur_active_width.at::<8>(crate::ix::U(((7i32) - 1) as usize))))).wrapping_add((*self.break_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))); __av_mem[crate::ix::U(((prev_r).wrapping_add(7i32)) as usize)].set_int(__v1246); }
                                                            { let __v1247 = ((__av_mem[crate::ix::U(((prev_r).wrapping_add(8i32)) as usize)].int()).wrapping_sub((*self.cur_active_width.at::<8>(crate::ix::U(((8i32) - 1) as usize))))).wrapping_add((*self.break_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))); __av_mem[crate::ix::U(((prev_r).wrapping_add(8i32)) as usize)].set_int(__v1247); }
                                                        }
                                                    }
                                                }
                                            } else {
                                                if (prev_r == active) {
                                                    {
                                                        { let __v1248 = (*self.break_width.at::<8>(crate::ix::U(((1i32) - 1) as usize))); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1248; }
                                                        { let __v1249 = (*self.break_width.at::<8>(crate::ix::U(((2i32) - 1) as usize))); self.active_width[crate::ix::U(((2i32) - 1) as usize)] = __v1249; }
                                                        { let __v1250 = (*self.break_width.at::<8>(crate::ix::U(((3i32) - 1) as usize))); self.active_width[crate::ix::U(((3i32) - 1) as usize)] = __v1250; }
                                                        { let __v1251 = (*self.break_width.at::<8>(crate::ix::U(((4i32) - 1) as usize))); self.active_width[crate::ix::U(((4i32) - 1) as usize)] = __v1251; }
                                                        { let __v1252 = (*self.break_width.at::<8>(crate::ix::U(((5i32) - 1) as usize))); self.active_width[crate::ix::U(((5i32) - 1) as usize)] = __v1252; }
                                                        { let __v1253 = (*self.break_width.at::<8>(crate::ix::U(((6i32) - 1) as usize))); self.active_width[crate::ix::U(((6i32) - 1) as usize)] = __v1253; }
                                                        if (__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) {
                                                            {
                                                                { let __v1254 = (*self.break_width.at::<8>(crate::ix::U(((7i32) - 1) as usize))); self.active_width[crate::ix::U(((7i32) - 1) as usize)] = __v1254; }
                                                                { let __v1255 = (*self.break_width.at::<8>(crate::ix::U(((8i32) - 1) as usize))); self.active_width[crate::ix::U(((8i32) - 1) as usize)] = __v1255; }
                                                            }
                                                        }
                                                    }
                                                } else {
                                                    {
                                                        q = self.get_node(delta_node_size);
                                                        __av_mem[crate::ix::U((q) as usize)].set_hh_rh(r);
                                                        __av_mem[crate::ix::U((q) as usize)].set_hh_b0(delta_node);
                                                        __av_mem[crate::ix::U((q) as usize)].set_hh_b1(0i32);
                                                        { let __v1256 = ((*self.break_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_sub((*self.cur_active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))); __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_int(__v1256); }
                                                        { let __v1257 = ((*self.break_width.at::<8>(crate::ix::U(((2i32) - 1) as usize)))).wrapping_sub((*self.cur_active_width.at::<8>(crate::ix::U(((2i32) - 1) as usize)))); __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].set_int(__v1257); }
                                                        { let __v1258 = ((*self.break_width.at::<8>(crate::ix::U(((3i32) - 1) as usize)))).wrapping_sub((*self.cur_active_width.at::<8>(crate::ix::U(((3i32) - 1) as usize)))); __av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].set_int(__v1258); }
                                                        { let __v1259 = ((*self.break_width.at::<8>(crate::ix::U(((4i32) - 1) as usize)))).wrapping_sub((*self.cur_active_width.at::<8>(crate::ix::U(((4i32) - 1) as usize)))); __av_mem[crate::ix::U(((q).wrapping_add(4i32)) as usize)].set_int(__v1259); }
                                                        { let __v1260 = ((*self.break_width.at::<8>(crate::ix::U(((5i32) - 1) as usize)))).wrapping_sub((*self.cur_active_width.at::<8>(crate::ix::U(((5i32) - 1) as usize)))); __av_mem[crate::ix::U(((q).wrapping_add(5i32)) as usize)].set_int(__v1260); }
                                                        { let __v1261 = ((*self.break_width.at::<8>(crate::ix::U(((6i32) - 1) as usize)))).wrapping_sub((*self.cur_active_width.at::<8>(crate::ix::U(((6i32) - 1) as usize)))); __av_mem[crate::ix::U(((q).wrapping_add(6i32)) as usize)].set_int(__v1261); }
                                                        if (__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) {
                                                            {
                                                                { let __v1262 = ((*self.break_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_sub((*self.cur_active_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))); __av_mem[crate::ix::U(((q).wrapping_add(7i32)) as usize)].set_int(__v1262); }
                                                                { let __v1263 = ((*self.break_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_sub((*self.cur_active_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))); __av_mem[crate::ix::U(((q).wrapping_add(8i32)) as usize)].set_int(__v1263); }
                                                            }
                                                        }
                                                        __av_mem[crate::ix::U((prev_r) as usize)].set_hh_rh(q);
                                                        prev_prev_r = prev_r;
                                                        prev_r = q;
                                                    }
                                                }
                                            }
                                            // §1013
                                            if ((((__av_eqtb[crate::ix::U(((29293i32) - 1) as usize)].int()) as i64).abs()) >= (((awful_bad).wrapping_sub(self.minimum_demerits)) as i64)) {
                                                self.minimum_demerits = 1073741822i32;
                                            } else {
                                                self.minimum_demerits = (self.minimum_demerits).wrapping_add((__av_eqtb[crate::ix::U(((29293i32) - 1) as usize)].int()).wrapping_abs());
                                            }
                                            {
                                                let __for_end_11 = tight_fit;
                                                fit_class = very_loose_fit;
                                                while fit_class <= __for_end_11 {
                                                    {
                                                        if ((*self.minimal_demerits.at::<4>(crate::ix::U((fit_class) as usize))) <= self.minimum_demerits) {
                                                            // §1022
                                                            {
                                                                q = self.get_node(passive_node_size);
                                                                { let __v1264 = self.passive; __av_mem[crate::ix::U((q) as usize)].set_hh_rh(__v1264); }
                                                                self.passive = q;
                                                                { let __v1265 = self.cur_p; __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_rh(__v1265); }
                                                                self.pass_number = (self.pass_number).wrapping_add(1i32);
                                                                { let __v1266 = self.pass_number; __av_mem[crate::ix::U((q) as usize)].set_hh_lh(__v1266); }
                                                                { let __v1267 = (*self.best_place.at::<4>(crate::ix::U((fit_class) as usize))); __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_lh(__v1267); }
                                                                q = self.get_node(self.active_node_size);
                                                                { let __v1268 = self.passive; __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_rh(__v1268); }
                                                                { let __v1269 = ((*self.best_pl_line.at::<4>(crate::ix::U((fit_class) as usize)))).wrapping_add(1i32); __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_lh(__v1269); }
                                                                __av_mem[crate::ix::U((q) as usize)].set_hh_b1(fit_class);
                                                                __av_mem[crate::ix::U((q) as usize)].set_hh_b0(break_type);
                                                                { let __v1270 = (*self.minimal_demerits.at::<4>(crate::ix::U((fit_class) as usize))); __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].set_int(__v1270); }
                                                                if self.do_last_line_fit {
                                                                    // §1852
                                                                    {
                                                                        { let __v1271 = (*self.best_pl_short.at::<4>(crate::ix::U((fit_class) as usize))); __av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].set_int(__v1271); }
                                                                        { let __v1272 = (*self.best_pl_glue.at::<4>(crate::ix::U((fit_class) as usize))); __av_mem[crate::ix::U(((q).wrapping_add(4i32)) as usize)].set_int(__v1272); }
                                                                    }
                                                                }
                                                                // §1022
                                                                __av_mem[crate::ix::U((q) as usize)].set_hh_rh(r);
                                                                __av_mem[crate::ix::U((prev_r) as usize)].set_hh_rh(q);
                                                                prev_r = q;
                                                                if (__av_eqtb[crate::ix::U(((29309i32) - 1) as usize)].int() > 0i32) {
                                                                    // §1023
                                                                    {
                                                                        self.print_nl(1352i32);
                                                                        self.print_int(((__av_mem[crate::ix::U((self.passive) as usize)].hh_lh()) as i64));
                                                                        self.print(1353i32);
                                                                        self.print_int((((__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_lh()).wrapping_sub(1i32)) as i64));
                                                                        self.print_char(46i32);
                                                                        self.print_int(((fit_class) as i64));
                                                                        if (break_type == hyphenated) {
                                                                            self.print_char(45i32);
                                                                        }
                                                                        self.print(1354i32);
                                                                        self.print_int(((__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].int()) as i64));
                                                                        if self.do_last_line_fit {
                                                                            // §1853
                                                                            {
                                                                                self.print(2093i32);
                                                                                self.print_scaled(__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int());
                                                                                if (self.cur_p == null) {
                                                                                    self.print(2094i32);
                                                                                } else {
                                                                                    self.print(1424i32);
                                                                                }
                                                                                self.print_scaled(__av_mem[crate::ix::U(((q).wrapping_add(4i32)) as usize)].int());
                                                                            }
                                                                        }
                                                                        // §1023
                                                                        self.print(1355i32);
                                                                        if (__av_mem[crate::ix::U(((self.passive).wrapping_add(1i32)) as usize)].hh_lh() == null) {
                                                                            self.print_char(48i32);
                                                                        } else {
                                                                            self.print_int(((__av_mem[crate::ix::U((__av_mem[crate::ix::U(((self.passive).wrapping_add(1i32)) as usize)].hh_lh()) as usize)].hh_lh()) as i64));
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                        }
                                                        // §1013
                                                        self.minimal_demerits[crate::ix::U((fit_class) as usize)] = awful_bad;
                                                    }
                                                    fit_class = fit_class.wrapping_add(1);
                                                }
                                            }
                                            self.minimum_demerits = awful_bad;
                                            // §1021
                                            if (r != last_active) {
                                                {
                                                    q = self.get_node(delta_node_size);
                                                    __av_mem[crate::ix::U((q) as usize)].set_hh_rh(r);
                                                    __av_mem[crate::ix::U((q) as usize)].set_hh_b0(delta_node);
                                                    __av_mem[crate::ix::U((q) as usize)].set_hh_b1(0i32);
                                                    { let __v1273 = ((*self.cur_active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_sub((*self.break_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))); __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_int(__v1273); }
                                                    { let __v1274 = ((*self.cur_active_width.at::<8>(crate::ix::U(((2i32) - 1) as usize)))).wrapping_sub((*self.break_width.at::<8>(crate::ix::U(((2i32) - 1) as usize)))); __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].set_int(__v1274); }
                                                    { let __v1275 = ((*self.cur_active_width.at::<8>(crate::ix::U(((3i32) - 1) as usize)))).wrapping_sub((*self.break_width.at::<8>(crate::ix::U(((3i32) - 1) as usize)))); __av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].set_int(__v1275); }
                                                    { let __v1276 = ((*self.cur_active_width.at::<8>(crate::ix::U(((4i32) - 1) as usize)))).wrapping_sub((*self.break_width.at::<8>(crate::ix::U(((4i32) - 1) as usize)))); __av_mem[crate::ix::U(((q).wrapping_add(4i32)) as usize)].set_int(__v1276); }
                                                    { let __v1277 = ((*self.cur_active_width.at::<8>(crate::ix::U(((5i32) - 1) as usize)))).wrapping_sub((*self.break_width.at::<8>(crate::ix::U(((5i32) - 1) as usize)))); __av_mem[crate::ix::U(((q).wrapping_add(5i32)) as usize)].set_int(__v1277); }
                                                    { let __v1278 = ((*self.cur_active_width.at::<8>(crate::ix::U(((6i32) - 1) as usize)))).wrapping_sub((*self.break_width.at::<8>(crate::ix::U(((6i32) - 1) as usize)))); __av_mem[crate::ix::U(((q).wrapping_add(6i32)) as usize)].set_int(__v1278); }
                                                    if (__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) {
                                                        {
                                                            { let __v1279 = ((*self.cur_active_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_sub((*self.break_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))); __av_mem[crate::ix::U(((q).wrapping_add(7i32)) as usize)].set_int(__v1279); }
                                                            { let __v1280 = ((*self.cur_active_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_sub((*self.break_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))); __av_mem[crate::ix::U(((q).wrapping_add(8i32)) as usize)].set_int(__v1280); }
                                                        }
                                                    }
                                                    __av_mem[crate::ix::U((prev_r) as usize)].set_hh_rh(q);
                                                    prev_prev_r = prev_r;
                                                    prev_r = q;
                                                }
                                            }
                                        }
                                    }
                                    // §1012
                                    if (r == last_active) {
                                        break 'l_exit_f;
                                    }
                                    // §1027
                                    if (l > self.easy_line) {
                                        {
                                            line_width = self.second_width;
                                            old_l = 268435454i32;
                                        }
                                    } else {
                                        {
                                            old_l = l;
                                            if (l > self.last_special_line) {
                                                line_width = self.second_width;
                                            } else {
                                                if (__av_eqtb[crate::ix::U(((par_shape_loc) - 1) as usize)].hh_rh() == null) {
                                                    line_width = self.first_width;
                                                } else {
                                                    line_width = __av_mem[crate::ix::U(((__av_eqtb[crate::ix::U(((par_shape_loc) - 1) as usize)].hh_rh()).wrapping_add((2i32).wrapping_mul(l))) as usize)].int();
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        // §1028
                        {
                            'l_L60_f: {
                                'l_found_f: {
                                    artificial_demerits = false;
                                    shortfall = (line_width).wrapping_sub((*self.cur_active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize))));
                                    if (__av_eqtb[crate::ix::U(((29361i32) - 1) as usize)].int() > 1i32) {
                                        shortfall = (shortfall).wrapping_add(self.total_pw(r, self.cur_p));
                                    }
                                    if ((__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) && (shortfall != 0i32)) {
                                        {
                                            margin_kern_stretch = 0i32;
                                            margin_kern_shrink = 0i32;
                                            if (__av_eqtb[crate::ix::U(((29361i32) - 1) as usize)].int() > 1i32) {
                                                // §823
                                                {
                                                    lp = self.last_leftmost_char;
                                                    rp = self.last_rightmost_char;
                                                    {
                                                        cp = self.avail;
                                                        if (cp == null) {
                                                            cp = self.get_avail();
                                                        } else {
                                                            {
                                                                self.avail = __av_mem[crate::ix::U((cp) as usize)].hh_rh();
                                                                __av_mem[crate::ix::U((cp) as usize)].set_hh_rh(null);
                                                                self.dl_new_node(cp);
                                                            }
                                                        }
                                                    }
                                                    if (lp != null) {
                                                        {
                                                            { let __v1281 = __av_mem[crate::ix::U((lp) as usize)].hh_b1(); __av_mem[crate::ix::U((cp) as usize)].set_hh_b1(__v1281); }
                                                            { let __v1282 = __av_mem[crate::ix::U((lp) as usize)].hh_b0(); __av_mem[crate::ix::U((cp) as usize)].set_hh_b0(__v1282); }
                                                            self.do_subst_font(cp, 1000i32);
                                                            if (__av_mem[crate::ix::U((cp) as usize)].hh_b0() != __av_mem[crate::ix::U((lp) as usize)].hh_b0()) {
                                                                margin_kern_stretch = ((margin_kern_stretch).wrapping_add(self.char_pw(lp, left_side))).wrapping_sub(self.char_pw(cp, left_side));
                                                            }
                                                            { let __v1283 = __av_mem[crate::ix::U((lp) as usize)].hh_b0(); __av_mem[crate::ix::U((cp) as usize)].set_hh_b0(__v1283); }
                                                            self.do_subst_font(cp, (1000i32).wrapping_neg());
                                                            if (__av_mem[crate::ix::U((cp) as usize)].hh_b0() != __av_mem[crate::ix::U((lp) as usize)].hh_b0()) {
                                                                margin_kern_shrink = ((margin_kern_shrink).wrapping_add(self.char_pw(cp, left_side))).wrapping_sub(self.char_pw(lp, left_side));
                                                            }
                                                        }
                                                    }
                                                    if (rp != null) {
                                                        {
                                                            { let __v1284 = __av_mem[crate::ix::U((rp) as usize)].hh_b1(); __av_mem[crate::ix::U((cp) as usize)].set_hh_b1(__v1284); }
                                                            { let __v1285 = __av_mem[crate::ix::U((rp) as usize)].hh_b0(); __av_mem[crate::ix::U((cp) as usize)].set_hh_b0(__v1285); }
                                                            self.do_subst_font(cp, 1000i32);
                                                            if (__av_mem[crate::ix::U((cp) as usize)].hh_b0() != __av_mem[crate::ix::U((rp) as usize)].hh_b0()) {
                                                                margin_kern_stretch = ((margin_kern_stretch).wrapping_add(self.char_pw(rp, left_side))).wrapping_sub(self.char_pw(cp, left_side));
                                                            }
                                                            { let __v1286 = __av_mem[crate::ix::U((rp) as usize)].hh_b0(); __av_mem[crate::ix::U((cp) as usize)].set_hh_b0(__v1286); }
                                                            self.do_subst_font(cp, (1000i32).wrapping_neg());
                                                            if (__av_mem[crate::ix::U((cp) as usize)].hh_b0() != __av_mem[crate::ix::U((rp) as usize)].hh_b0()) {
                                                                margin_kern_shrink = ((margin_kern_shrink).wrapping_add(self.char_pw(cp, left_side))).wrapping_sub(self.char_pw(rp, left_side));
                                                            }
                                                        }
                                                    }
                                                    {
                                                        { let __v1287 = self.avail; __av_mem[crate::ix::U((cp) as usize)].set_hh_rh(__v1287); }
                                                        self.avail = cp;
                                                    }
                                                }
                                            }
                                            // §1028
                                            if ((shortfall > 0i32) && (((*self.cur_active_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_add(margin_kern_stretch) > 0i32)) {
                                                {
                                                    if (((*self.cur_active_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_add(margin_kern_stretch) > shortfall) {
                                                        shortfall = ((((*self.cur_active_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_add(margin_kern_stretch)).total_div((self.max_stretch_ratio).total_div(self.cur_font_step)) / 2i32);
                                                    } else {
                                                        shortfall = (shortfall).wrapping_sub(((*self.cur_active_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_add(margin_kern_stretch));
                                                    }
                                                }
                                            } else {
                                                if ((shortfall < 0i32) && (((*self.cur_active_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_add(margin_kern_shrink) > 0i32)) {
                                                    {
                                                        if (((*self.cur_active_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_add(margin_kern_shrink) > (shortfall).wrapping_neg()) {
                                                            shortfall = (((((*self.cur_active_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_add(margin_kern_shrink)).total_div((self.max_shrink_ratio).total_div(self.cur_font_step)) / 2i32)).wrapping_neg();
                                                        } else {
                                                            shortfall = (shortfall).wrapping_add(((*self.cur_active_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_add(margin_kern_shrink));
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    if (shortfall > 0i32) {
                                        // §1029
                                        if ((((*self.cur_active_width.at::<8>(crate::ix::U(((3i32) - 1) as usize))) != 0i32) || ((*self.cur_active_width.at::<8>(crate::ix::U(((4i32) - 1) as usize))) != 0i32)) || ((*self.cur_active_width.at::<8>(crate::ix::U(((5i32) - 1) as usize))) != 0i32)) {
                                            {
                                                if self.do_last_line_fit {
                                                    {
                                                        if (self.cur_p == null) {
                                                            // §1847
                                                            {
                                                                'l_not_found_f: {
                                                                    if ((__av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int() == 0i32) || (__av_mem[crate::ix::U(((r).wrapping_add(4i32)) as usize)].int() <= 0i32)) {
                                                                        break 'l_not_found_f;
                                                                    }
                                                                    if ((((*self.cur_active_width.at::<8>(crate::ix::U(((3i32) - 1) as usize))) != (*self.fill_width.at::<3>(crate::ix::U((0i32) as usize)))) || ((*self.cur_active_width.at::<8>(crate::ix::U(((4i32) - 1) as usize))) != (*self.fill_width.at::<3>(crate::ix::U((1i32) as usize))))) || ((*self.cur_active_width.at::<8>(crate::ix::U(((5i32) - 1) as usize))) != (*self.fill_width.at::<3>(crate::ix::U((2i32) as usize))))) {
                                                                        break 'l_not_found_f;
                                                                    }
                                                                    if (__av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int() > 0i32) {
                                                                        g = (*self.cur_active_width.at::<8>(crate::ix::U(((2i32) - 1) as usize)));
                                                                    } else {
                                                                        g = (*self.cur_active_width.at::<8>(crate::ix::U(((6i32) - 1) as usize)));
                                                                    }
                                                                    if (g <= 0i32) {
                                                                        break 'l_not_found_f;
                                                                    }
                                                                    self.arith_error = false;
                                                                    g = self.fract(g, __av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int(), __av_mem[crate::ix::U(((r).wrapping_add(4i32)) as usize)].int(), max_dimen);
                                                                    if (__av_eqtb[crate::ix::U(((29385i32) - 1) as usize)].int() < 1000i32) {
                                                                        g = self.fract(g, __av_eqtb[crate::ix::U(((29385i32) - 1) as usize)].int(), 1000i32, max_dimen);
                                                                    }
                                                                    if self.arith_error {
                                                                        if (__av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int() > 0i32) {
                                                                            g = max_dimen;
                                                                        } else {
                                                                            g = (1073741823i32).wrapping_neg();
                                                                        }
                                                                    }
                                                                    if (g > 0i32) {
                                                                        // §1848
                                                                        {
                                                                            if (g > shortfall) {
                                                                                g = shortfall;
                                                                            }
                                                                            if (g > 7230584i32) {
                                                                                if ((*self.cur_active_width.at::<8>(crate::ix::U(((2i32) - 1) as usize))) < 1663497i32) {
                                                                                    {
                                                                                        b = inf_bad;
                                                                                        fit_class = very_loose_fit;
                                                                                        break 'l_found_f;
                                                                                    }
                                                                                }
                                                                            }
                                                                            b = self.badness(g, (*self.cur_active_width.at::<8>(crate::ix::U(((2i32) - 1) as usize))));
                                                                            if (b > 12i32) {
                                                                                if (b > 99i32) {
                                                                                    fit_class = very_loose_fit;
                                                                                } else {
                                                                                    fit_class = loose_fit;
                                                                                }
                                                                            } else {
                                                                                fit_class = decent_fit;
                                                                            }
                                                                            break 'l_found_f;
                                                                        }
                                                                    } else {
                                                                        // §1847
                                                                        if (g < 0i32) {
                                                                            // §1849
                                                                            {
                                                                                if ((g).wrapping_neg() > (*self.cur_active_width.at::<8>(crate::ix::U(((6i32) - 1) as usize)))) {
                                                                                    g = ((*self.cur_active_width.at::<8>(crate::ix::U(((6i32) - 1) as usize)))).wrapping_neg();
                                                                                }
                                                                                b = self.badness((g).wrapping_neg(), (*self.cur_active_width.at::<8>(crate::ix::U(((6i32) - 1) as usize))));
                                                                                if (b > 12i32) {
                                                                                    fit_class = tight_fit;
                                                                                } else {
                                                                                    fit_class = decent_fit;
                                                                                }
                                                                                break 'l_found_f;
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                                // §1847
                                                            }
                                                        }
                                                        // §1029
                                                        shortfall = 0i32;
                                                    }
                                                }
                                                b = 0i32;
                                                fit_class = decent_fit;
                                            }
                                        } else {
                                            {
                                                'l_done1_f: {
                                                    if (shortfall > 7230584i32) {
                                                        if ((*self.cur_active_width.at::<8>(crate::ix::U(((2i32) - 1) as usize))) < 1663497i32) {
                                                            {
                                                                b = inf_bad;
                                                                fit_class = very_loose_fit;
                                                                break 'l_done1_f;
                                                            }
                                                        }
                                                    }
                                                    b = self.badness(shortfall, (*self.cur_active_width.at::<8>(crate::ix::U(((2i32) - 1) as usize))));
                                                    if (b > 12i32) {
                                                        if (b > 99i32) {
                                                            fit_class = very_loose_fit;
                                                        } else {
                                                            fit_class = loose_fit;
                                                        }
                                                    } else {
                                                        fit_class = decent_fit;
                                                    }
                                                }
                                            }
                                        }
                                    } else {
                                        // §1030
                                        {
                                            if ((shortfall).wrapping_neg() > (*self.cur_active_width.at::<8>(crate::ix::U(((6i32) - 1) as usize)))) {
                                                b = 10001i32;
                                            } else {
                                                b = self.badness((shortfall).wrapping_neg(), (*self.cur_active_width.at::<8>(crate::ix::U(((6i32) - 1) as usize))));
                                            }
                                            if (b > 12i32) {
                                                fit_class = tight_fit;
                                            } else {
                                                fit_class = decent_fit;
                                            }
                                        }
                                    }
                                    // §1028
                                    if self.do_last_line_fit {
                                        // §1850
                                        {
                                            if (self.cur_p == null) {
                                                shortfall = 0i32;
                                            }
                                            if (shortfall > 0i32) {
                                                g = (*self.cur_active_width.at::<8>(crate::ix::U(((2i32) - 1) as usize)));
                                            } else {
                                                if (shortfall < 0i32) {
                                                    g = (*self.cur_active_width.at::<8>(crate::ix::U(((6i32) - 1) as usize)));
                                                } else {
                                                    g = 0i32;
                                                }
                                            }
                                        }
                                    }
                                }
                                // §1028
                                if ((b > inf_bad) || (pi == (10000i32).wrapping_neg())) {
                                    // §1031
                                    {
                                        if (((self.final_pass && (self.minimum_demerits == awful_bad)) && (__av_mem[crate::ix::U((r) as usize)].hh_rh() == last_active)) && (prev_r == active)) {
                                            artificial_demerits = true;
                                        } else {
                                            if (b > self.threshold) {
                                                break 'l_L60_f;
                                            }
                                        }
                                        node_r_stays_active = false;
                                    }
                                } else {
                                    // §1028
                                    {
                                        prev_r = r;
                                        if (b > self.threshold) {
                                            continue 'l_continue_b;
                                        }
                                        node_r_stays_active = true;
                                    }
                                }
                                // §1032
                                if artificial_demerits {
                                    d = 0i32;
                                } else {
                                    // §1036
                                    {
                                        d = (__av_eqtb[crate::ix::U(((29279i32) - 1) as usize)].int()).wrapping_add(b);
                                        if ((((d) as i64).abs()) >= ((10000i32) as i64)) {
                                            d = 100000000i32;
                                        } else {
                                            d = (d).wrapping_mul(d);
                                        }
                                        if (pi != 0i32) {
                                            if (pi > 0i32) {
                                                d = (d).wrapping_add((pi).wrapping_mul(pi));
                                            } else {
                                                if (pi > (10000i32).wrapping_neg()) {
                                                    d = (d).wrapping_sub((pi).wrapping_mul(pi));
                                                }
                                            }
                                        }
                                        if ((break_type == hyphenated) && (__av_mem[crate::ix::U((r) as usize)].hh_b0() == hyphenated)) {
                                            if (self.cur_p != null) {
                                                d = (d).wrapping_add(__av_eqtb[crate::ix::U(((29291i32) - 1) as usize)].int());
                                            } else {
                                                d = (d).wrapping_add(__av_eqtb[crate::ix::U(((29292i32) - 1) as usize)].int());
                                            }
                                        }
                                        if (((((fit_class).wrapping_sub(__av_mem[crate::ix::U((r) as usize)].hh_b1())) as i64).abs()) > ((1i32) as i64)) {
                                            d = (d).wrapping_add(__av_eqtb[crate::ix::U(((29293i32) - 1) as usize)].int());
                                        }
                                    }
                                }
                                // §1032
                                if (__av_eqtb[crate::ix::U(((29309i32) - 1) as usize)].int() > 0i32) {
                                    // §1033
                                    {
                                        if (self.printed_node != self.cur_p) {
                                            // §1034
                                            {
                                                self.print_nl(345i32);
                                                if (self.cur_p == null) {
                                                    self.short_display(__av_mem[crate::ix::U((self.printed_node) as usize)].hh_rh());
                                                } else {
                                                    {
                                                        save_link = __av_mem[crate::ix::U((self.cur_p) as usize)].hh_rh();
                                                        { let __ix1288 = self.cur_p; __av_mem[crate::ix::U((__ix1288) as usize)].set_hh_rh(null); }
                                                        self.print_nl(345i32);
                                                        self.short_display(__av_mem[crate::ix::U((self.printed_node) as usize)].hh_rh());
                                                        { let __ix1289 = self.cur_p; __av_mem[crate::ix::U((__ix1289) as usize)].set_hh_rh(save_link); }
                                                    }
                                                }
                                                self.printed_node = self.cur_p;
                                            }
                                        }
                                        // §1033
                                        self.print_nl(64i32);
                                        if (self.cur_p == null) {
                                            self.print_esc(691i32);
                                        } else {
                                            if (__av_mem[crate::ix::U((self.cur_p) as usize)].hh_b0() != glue_node) {
                                                {
                                                    if (__av_mem[crate::ix::U((self.cur_p) as usize)].hh_b0() == penalty_node) {
                                                        self.print_esc(620i32);
                                                    } else {
                                                        if (__av_mem[crate::ix::U((self.cur_p) as usize)].hh_b0() == disc_node) {
                                                            self.print_esc(358i32);
                                                        } else {
                                                            if (__av_mem[crate::ix::U((self.cur_p) as usize)].hh_b0() == kern_node) {
                                                                self.print_esc(322i32);
                                                            } else {
                                                                self.print_esc(352i32);
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                        self.print(1356i32);
                                        if (__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].hh_rh() == null) {
                                            self.print_char(48i32);
                                        } else {
                                            self.print_int(((__av_mem[crate::ix::U((__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].hh_rh()) as usize)].hh_lh()) as i64));
                                        }
                                        self.print(1357i32);
                                        if (b > inf_bad) {
                                            self.print_char(42i32);
                                        } else {
                                            self.print_int(((b) as i64));
                                        }
                                        self.print(1358i32);
                                        self.print_int(((pi) as i64));
                                        self.print(1359i32);
                                        if artificial_demerits {
                                            self.print_char(42i32);
                                        } else {
                                            self.print_int(((d) as i64));
                                        }
                                    }
                                }
                                // §1032
                                d = (d).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].int());
                                if (d <= (*self.minimal_demerits.at::<4>(crate::ix::U((fit_class) as usize)))) {
                                    {
                                        self.minimal_demerits[crate::ix::U((fit_class) as usize)] = d;
                                        { let __v1290 = __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].hh_rh(); self.best_place[crate::ix::U((fit_class) as usize)] = __v1290; }
                                        self.best_pl_line[crate::ix::U((fit_class) as usize)] = l;
                                        if self.do_last_line_fit {
                                            // §1851
                                            {
                                                self.best_pl_short[crate::ix::U((fit_class) as usize)] = shortfall;
                                                self.best_pl_glue[crate::ix::U((fit_class) as usize)] = g;
                                            }
                                        }
                                        // §1032
                                        if (d < self.minimum_demerits) {
                                            self.minimum_demerits = d;
                                        }
                                    }
                                }
                                // §1028
                                if node_r_stays_active {
                                    continue 'l_continue_b;
                                }
                            }
                            { let __v1291 = __av_mem[crate::ix::U((r) as usize)].hh_rh(); __av_mem[crate::ix::U((prev_r) as usize)].set_hh_rh(__v1291); }
                            // §1037
                            self.free_node(r, self.active_node_size);
                            if (prev_r == active) {
                                // §1038
                                {
                                    r = __av_mem[crate::ix::U((active) as usize)].hh_rh();
                                    if (__av_mem[crate::ix::U((r) as usize)].hh_b0() == delta_node) {
                                        {
                                            { let __v1292 = ((*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1292; }
                                            { let __v1293 = ((*self.active_width.at::<8>(crate::ix::U(((2i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].int()); self.active_width[crate::ix::U(((2i32) - 1) as usize)] = __v1293; }
                                            { let __v1294 = ((*self.active_width.at::<8>(crate::ix::U(((3i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int()); self.active_width[crate::ix::U(((3i32) - 1) as usize)] = __v1294; }
                                            { let __v1295 = ((*self.active_width.at::<8>(crate::ix::U(((4i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(4i32)) as usize)].int()); self.active_width[crate::ix::U(((4i32) - 1) as usize)] = __v1295; }
                                            { let __v1296 = ((*self.active_width.at::<8>(crate::ix::U(((5i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)].int()); self.active_width[crate::ix::U(((5i32) - 1) as usize)] = __v1296; }
                                            { let __v1297 = ((*self.active_width.at::<8>(crate::ix::U(((6i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(6i32)) as usize)].int()); self.active_width[crate::ix::U(((6i32) - 1) as usize)] = __v1297; }
                                            if (__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) {
                                                {
                                                    { let __v1298 = ((*self.active_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(7i32)) as usize)].int()); self.active_width[crate::ix::U(((7i32) - 1) as usize)] = __v1298; }
                                                    { let __v1299 = ((*self.active_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(8i32)) as usize)].int()); self.active_width[crate::ix::U(((8i32) - 1) as usize)] = __v1299; }
                                                }
                                            }
                                            { let __v1300 = (*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize))); self.cur_active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1300; }
                                            { let __v1301 = (*self.active_width.at::<8>(crate::ix::U(((2i32) - 1) as usize))); self.cur_active_width[crate::ix::U(((2i32) - 1) as usize)] = __v1301; }
                                            { let __v1302 = (*self.active_width.at::<8>(crate::ix::U(((3i32) - 1) as usize))); self.cur_active_width[crate::ix::U(((3i32) - 1) as usize)] = __v1302; }
                                            { let __v1303 = (*self.active_width.at::<8>(crate::ix::U(((4i32) - 1) as usize))); self.cur_active_width[crate::ix::U(((4i32) - 1) as usize)] = __v1303; }
                                            { let __v1304 = (*self.active_width.at::<8>(crate::ix::U(((5i32) - 1) as usize))); self.cur_active_width[crate::ix::U(((5i32) - 1) as usize)] = __v1304; }
                                            { let __v1305 = (*self.active_width.at::<8>(crate::ix::U(((6i32) - 1) as usize))); self.cur_active_width[crate::ix::U(((6i32) - 1) as usize)] = __v1305; }
                                            if (__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) {
                                                {
                                                    { let __v1306 = (*self.active_width.at::<8>(crate::ix::U(((7i32) - 1) as usize))); self.cur_active_width[crate::ix::U(((7i32) - 1) as usize)] = __v1306; }
                                                    { let __v1307 = (*self.active_width.at::<8>(crate::ix::U(((8i32) - 1) as usize))); self.cur_active_width[crate::ix::U(((8i32) - 1) as usize)] = __v1307; }
                                                }
                                            }
                                            { let __v1308 = __av_mem[crate::ix::U((r) as usize)].hh_rh(); __av_mem[crate::ix::U((active) as usize)].set_hh_rh(__v1308); }
                                            self.free_node(r, delta_node_size);
                                        }
                                    }
                                }
                            } else {
                                // §1037
                                if (__av_mem[crate::ix::U((prev_r) as usize)].hh_b0() == delta_node) {
                                    {
                                        r = __av_mem[crate::ix::U((prev_r) as usize)].hh_rh();
                                        if (r == last_active) {
                                            {
                                                { let __v1309 = ((*self.cur_active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_sub(__av_mem[crate::ix::U(((prev_r).wrapping_add(1i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1309; }
                                                { let __v1310 = ((*self.cur_active_width.at::<8>(crate::ix::U(((2i32) - 1) as usize)))).wrapping_sub(__av_mem[crate::ix::U(((prev_r).wrapping_add(2i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((2i32) - 1) as usize)] = __v1310; }
                                                { let __v1311 = ((*self.cur_active_width.at::<8>(crate::ix::U(((3i32) - 1) as usize)))).wrapping_sub(__av_mem[crate::ix::U(((prev_r).wrapping_add(3i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((3i32) - 1) as usize)] = __v1311; }
                                                { let __v1312 = ((*self.cur_active_width.at::<8>(crate::ix::U(((4i32) - 1) as usize)))).wrapping_sub(__av_mem[crate::ix::U(((prev_r).wrapping_add(4i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((4i32) - 1) as usize)] = __v1312; }
                                                { let __v1313 = ((*self.cur_active_width.at::<8>(crate::ix::U(((5i32) - 1) as usize)))).wrapping_sub(__av_mem[crate::ix::U(((prev_r).wrapping_add(5i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((5i32) - 1) as usize)] = __v1313; }
                                                { let __v1314 = ((*self.cur_active_width.at::<8>(crate::ix::U(((6i32) - 1) as usize)))).wrapping_sub(__av_mem[crate::ix::U(((prev_r).wrapping_add(6i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((6i32) - 1) as usize)] = __v1314; }
                                                if (__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) {
                                                    {
                                                        { let __v1315 = ((*self.cur_active_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_sub(__av_mem[crate::ix::U(((prev_r).wrapping_add(7i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((7i32) - 1) as usize)] = __v1315; }
                                                        { let __v1316 = ((*self.cur_active_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_sub(__av_mem[crate::ix::U(((prev_r).wrapping_add(8i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((8i32) - 1) as usize)] = __v1316; }
                                                    }
                                                }
                                                __av_mem[crate::ix::U((prev_prev_r) as usize)].set_hh_rh(last_active);
                                                self.free_node(prev_r, delta_node_size);
                                                prev_r = prev_prev_r;
                                            }
                                        } else {
                                            if (__av_mem[crate::ix::U((r) as usize)].hh_b0() == delta_node) {
                                                {
                                                    { let __v1317 = ((*self.cur_active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1317; }
                                                    { let __v1318 = ((*self.cur_active_width.at::<8>(crate::ix::U(((2i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((2i32) - 1) as usize)] = __v1318; }
                                                    { let __v1319 = ((*self.cur_active_width.at::<8>(crate::ix::U(((3i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((3i32) - 1) as usize)] = __v1319; }
                                                    { let __v1320 = ((*self.cur_active_width.at::<8>(crate::ix::U(((4i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(4i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((4i32) - 1) as usize)] = __v1320; }
                                                    { let __v1321 = ((*self.cur_active_width.at::<8>(crate::ix::U(((5i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((5i32) - 1) as usize)] = __v1321; }
                                                    { let __v1322 = ((*self.cur_active_width.at::<8>(crate::ix::U(((6i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(6i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((6i32) - 1) as usize)] = __v1322; }
                                                    if (__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) {
                                                        {
                                                            { let __v1323 = ((*self.cur_active_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(7i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((7i32) - 1) as usize)] = __v1323; }
                                                            { let __v1324 = ((*self.cur_active_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(8i32)) as usize)].int()); self.cur_active_width[crate::ix::U(((8i32) - 1) as usize)] = __v1324; }
                                                        }
                                                    }
                                                    { let __v1325 = (__av_mem[crate::ix::U(((prev_r).wrapping_add(1i32)) as usize)].int()).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].int()); __av_mem[crate::ix::U(((prev_r).wrapping_add(1i32)) as usize)].set_int(__v1325); }
                                                    { let __v1326 = (__av_mem[crate::ix::U(((prev_r).wrapping_add(2i32)) as usize)].int()).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].int()); __av_mem[crate::ix::U(((prev_r).wrapping_add(2i32)) as usize)].set_int(__v1326); }
                                                    { let __v1327 = (__av_mem[crate::ix::U(((prev_r).wrapping_add(3i32)) as usize)].int()).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int()); __av_mem[crate::ix::U(((prev_r).wrapping_add(3i32)) as usize)].set_int(__v1327); }
                                                    { let __v1328 = (__av_mem[crate::ix::U(((prev_r).wrapping_add(4i32)) as usize)].int()).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(4i32)) as usize)].int()); __av_mem[crate::ix::U(((prev_r).wrapping_add(4i32)) as usize)].set_int(__v1328); }
                                                    { let __v1329 = (__av_mem[crate::ix::U(((prev_r).wrapping_add(5i32)) as usize)].int()).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)].int()); __av_mem[crate::ix::U(((prev_r).wrapping_add(5i32)) as usize)].set_int(__v1329); }
                                                    { let __v1330 = (__av_mem[crate::ix::U(((prev_r).wrapping_add(6i32)) as usize)].int()).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(6i32)) as usize)].int()); __av_mem[crate::ix::U(((prev_r).wrapping_add(6i32)) as usize)].set_int(__v1330); }
                                                    if (__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) {
                                                        {
                                                            { let __v1331 = (__av_mem[crate::ix::U(((prev_r).wrapping_add(7i32)) as usize)].int()).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(7i32)) as usize)].int()); __av_mem[crate::ix::U(((prev_r).wrapping_add(7i32)) as usize)].set_int(__v1331); }
                                                            { let __v1332 = (__av_mem[crate::ix::U(((prev_r).wrapping_add(8i32)) as usize)].int()).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(8i32)) as usize)].int()); __av_mem[crate::ix::U(((prev_r).wrapping_add(8i32)) as usize)].set_int(__v1332); }
                                                        }
                                                    }
                                                    { let __v1333 = __av_mem[crate::ix::U((r) as usize)].hh_rh(); __av_mem[crate::ix::U((prev_r) as usize)].set_hh_rh(__v1333); }
                                                    self.free_node(r, delta_node_size);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        break 'l_continue_b;
                    }
                }
            }
        }
        // §1006
        if (self.cur_p == self.printed_node) {
            // §1035
            if (self.cur_p != null) {
                if (__av_mem[crate::ix::U((self.cur_p) as usize)].hh_b0() == disc_node) {
                    {
                        t = __av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1();
                        while (t > 0i32) {
                            {
                                t = (t).wrapping_sub(1i32);
                                self.printed_node = __av_mem[crate::ix::U((self.printed_node) as usize)].hh_rh();
                            }
                        }
                    }
                }
            }
        }
    }

    /// The total number of lines that will be set by `post_line_break`
    /// is `best_line-prev_graf-1`. The last breakpoint is specified by
    /// `break_node(best_bet)`, and this passive node points to the other breakpoints
    /// via the `prev_break` links. The finishing-up phase starts by linking the
    /// relevant passive nodes in forward order, changing `prev_break` to
    /// `next_break`. (The `next_break` fields actually reside in the same memory
    /// space as the `prev_break` fields did, but we give them a new name because
    /// of their new significance.) Then the lines are justified, one by one.
    // §1054
    pub fn post_line_break(&mut self, mut d: bool) {
        let mut q: halfword = 0; // §1054
        let mut r: halfword = 0; // §1054
        let mut s: halfword = 0; // §1054
        let mut p: halfword = 0; // §1054
        let mut k: halfword = 0; // §1054
        let mut w: scaled = 0; // §1054
        let mut glue_break: bool = false; // §1054
        let mut ptmp: halfword = 0; // §1054
        let mut disc_break: bool = false; // §1054
        let mut post_disc_break: bool = false; // §1054
        let mut cur_width: scaled = 0; // §1054
        let mut cur_indent: scaled = 0; // §1054
        let mut t: quarterword = 0; // §1054
        let mut pen: i32 = 0; // §1054
        let mut cur_line: halfword = 0; // §1054
        let mut LR_ptr: halfword = 0; // §1054
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        LR_ptr = self.cur_list.eTeX_aux_field;
        // §1055
        q = __av_mem[crate::ix::U(((self.best_bet).wrapping_add(1i32)) as usize)].hh_rh();
        self.cur_p = null;
        loop {
            r = q;
            q = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_lh();
            { let __v1334 = self.cur_p; __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].set_hh_lh(__v1334); }
            self.cur_p = r;
            if (q == null) { break; }
        }
        // §1054
        cur_line = (self.cur_list.pg_field).wrapping_add(1i32);
        loop {
            'l_done_f: {
                // §1057
                if (__av_eqtb[crate::ix::U(((29389i32) - 1) as usize)].int() > 0i32) {
                    // §1708
                    {
                        q = __av_mem[crate::ix::U((temp_head) as usize)].hh_rh();
                        if (LR_ptr != null) {
                            {
                                self.temp_ptr = LR_ptr;
                                r = q;
                                loop {
                                    s = self.new_math(0i32, (__av_mem[crate::ix::U((self.temp_ptr) as usize)].hh_lh()).wrapping_sub(1i32));
                                    __av_mem[crate::ix::U((s) as usize)].set_hh_rh(r);
                                    r = s;
                                    self.temp_ptr = __av_mem[crate::ix::U((self.temp_ptr) as usize)].hh_rh();
                                    if (self.temp_ptr == null) { break; }
                                }
                                __av_mem[crate::ix::U((temp_head) as usize)].set_hh_rh(r);
                            }
                        }
                        while (q != __av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_rh()) {
                            {
                                if (!(q >= self.hi_mem_min)) {
                                    if (__av_mem[crate::ix::U((q) as usize)].hh_b0() == math_node) {
                                        // §1709
                                        if (((__av_mem[crate::ix::U((q) as usize)].hh_b1()) % 2) != 0) {
                                            {
                                                if (LR_ptr != null) {
                                                    if (__av_mem[crate::ix::U((LR_ptr) as usize)].hh_lh() == ((L_code).wrapping_mul((__av_mem[crate::ix::U((q) as usize)].hh_b1() / L_code))).wrapping_add(3i32)) {
                                                        {
                                                            self.temp_ptr = LR_ptr;
                                                            LR_ptr = __av_mem[crate::ix::U((self.temp_ptr) as usize)].hh_rh();
                                                            {
                                                                { let __ix1335 = self.temp_ptr; let __v1336 = self.avail; __av_mem[crate::ix::U((__ix1335) as usize)].set_hh_rh(__v1336); }
                                                                self.avail = self.temp_ptr;
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        } else {
                                            {
                                                self.temp_ptr = self.get_avail();
                                                { let __ix1337 = self.temp_ptr; let __v1338 = ((L_code).wrapping_mul((__av_mem[crate::ix::U((q) as usize)].hh_b1() / L_code))).wrapping_add(3i32); __av_mem[crate::ix::U((__ix1337) as usize)].set_hh_lh(__v1338); }
                                                { let __ix1339 = self.temp_ptr; __av_mem[crate::ix::U((__ix1339) as usize)].set_hh_rh(LR_ptr); }
                                                LR_ptr = self.temp_ptr;
                                            }
                                        }
                                    }
                                }
                                // §1708
                                q = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                            }
                        }
                    }
                }
                // §1058
                q = __av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_rh();
                disc_break = false;
                post_disc_break = false;
                glue_break = false;
                if (q != null) {
                    if (__av_mem[crate::ix::U((q) as usize)].hh_b0() == glue_node) {
                        {
                            self.delete_glue_ref(__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_lh());
                            { let __v1340 = __av_eqtb[crate::ix::U(((26636i32) - 1) as usize)].hh_rh(); __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_lh(__v1340); }
                            __av_mem[crate::ix::U((q) as usize)].set_hh_b1(9i32);
                            { let __ix1341 = __av_eqtb[crate::ix::U(((26636i32) - 1) as usize)].hh_rh(); let __v1342 = (__av_mem[crate::ix::U((__av_eqtb[crate::ix::U(((26636i32) - 1) as usize)].hh_rh()) as usize)].hh_rh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1341) as usize)].set_hh_rh(__v1342); }
                            glue_break = true;
                            break 'l_done_f;
                        }
                    } else {
                        {
                            if (__av_mem[crate::ix::U((q) as usize)].hh_b0() == disc_node) {
                                // §1059
                                {
                                    t = __av_mem[crate::ix::U((q) as usize)].hh_b1();
                                    // §1060
                                    if (t == 0i32) {
                                        r = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                                    } else {
                                        {
                                            r = q;
                                            while (t > 1i32) {
                                                {
                                                    r = __av_mem[crate::ix::U((r) as usize)].hh_rh();
                                                    t = (t).wrapping_sub(1i32);
                                                }
                                            }
                                            s = __av_mem[crate::ix::U((r) as usize)].hh_rh();
                                            r = __av_mem[crate::ix::U((s) as usize)].hh_rh();
                                            __av_mem[crate::ix::U((s) as usize)].set_hh_rh(null);
                                            self.flush_node_list(__av_mem[crate::ix::U((q) as usize)].hh_rh());
                                            __av_mem[crate::ix::U((q) as usize)].set_hh_b1(0i32);
                                        }
                                    }
                                    // §1059
                                    if (__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_rh() != null) {
                                        // §1061
                                        {
                                            s = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_rh();
                                            while (__av_mem[crate::ix::U((s) as usize)].hh_rh() != null) {
                                                s = __av_mem[crate::ix::U((s) as usize)].hh_rh();
                                            }
                                            __av_mem[crate::ix::U((s) as usize)].set_hh_rh(r);
                                            r = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_rh();
                                            __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_rh(null);
                                            post_disc_break = true;
                                        }
                                    }
                                    // §1059
                                    if (__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_lh() != null) {
                                        // §1062
                                        {
                                            s = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_lh();
                                            __av_mem[crate::ix::U((q) as usize)].set_hh_rh(s);
                                            while (__av_mem[crate::ix::U((s) as usize)].hh_rh() != null) {
                                                s = __av_mem[crate::ix::U((s) as usize)].hh_rh();
                                            }
                                            __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_lh(null);
                                            q = s;
                                        }
                                    }
                                    // §1059
                                    __av_mem[crate::ix::U((q) as usize)].set_hh_rh(r);
                                    disc_break = true;
                                }
                            } else {
                                // §1058
                                if (__av_mem[crate::ix::U((q) as usize)].hh_b0() == kern_node) {
                                    __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_int(0i32);
                                } else {
                                    if (__av_mem[crate::ix::U((q) as usize)].hh_b0() == math_node) {
                                        {
                                            __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_int(0i32);
                                            if (__av_eqtb[crate::ix::U(((29389i32) - 1) as usize)].int() > 0i32) {
                                                // §1709
                                                if (((__av_mem[crate::ix::U((q) as usize)].hh_b1()) % 2) != 0) {
                                                    {
                                                        if (LR_ptr != null) {
                                                            if (__av_mem[crate::ix::U((LR_ptr) as usize)].hh_lh() == ((L_code).wrapping_mul((__av_mem[crate::ix::U((q) as usize)].hh_b1() / L_code))).wrapping_add(3i32)) {
                                                                {
                                                                    self.temp_ptr = LR_ptr;
                                                                    LR_ptr = __av_mem[crate::ix::U((self.temp_ptr) as usize)].hh_rh();
                                                                    {
                                                                        { let __ix1343 = self.temp_ptr; let __v1344 = self.avail; __av_mem[crate::ix::U((__ix1343) as usize)].set_hh_rh(__v1344); }
                                                                        self.avail = self.temp_ptr;
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                } else {
                                                    {
                                                        self.temp_ptr = self.get_avail();
                                                        { let __ix1345 = self.temp_ptr; let __v1346 = ((L_code).wrapping_mul((__av_mem[crate::ix::U((q) as usize)].hh_b1() / L_code))).wrapping_add(3i32); __av_mem[crate::ix::U((__ix1345) as usize)].set_hh_lh(__v1346); }
                                                        { let __ix1347 = self.temp_ptr; __av_mem[crate::ix::U((__ix1347) as usize)].set_hh_rh(LR_ptr); }
                                                        LR_ptr = self.temp_ptr;
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                } else {
                    // §1058
                    {
                        q = temp_head;
                        while (__av_mem[crate::ix::U((q) as usize)].hh_rh() != null) {
                            q = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                        }
                    }
                }
            }
            if (__av_eqtb[crate::ix::U(((29361i32) - 1) as usize)].int() > 0i32) {
                {
                    if (disc_break && ((q >= self.hi_mem_min) || (__av_mem[crate::ix::U((q) as usize)].hh_b0() != disc_node))) {
                        {
                            p = q;
                            ptmp = p;
                        }
                    } else {
                        {
                            p = self.prev_rightmost(__av_mem[crate::ix::U((temp_head) as usize)].hh_rh(), q);
                            ptmp = p;
                            p = self.find_protchar_right(__av_mem[crate::ix::U((temp_head) as usize)].hh_rh(), p);
                        }
                    }
                    w = self.char_pw(p, right_side);
                    if (w != 0i32) {
                        {
                            k = self.new_margin_kern((w).wrapping_neg(), self.last_rightmost_char, right_side);
                            { let __v1348 = __av_mem[crate::ix::U((ptmp) as usize)].hh_rh(); __av_mem[crate::ix::U((k) as usize)].set_hh_rh(__v1348); }
                            __av_mem[crate::ix::U((ptmp) as usize)].set_hh_rh(k);
                            if (ptmp == q) {
                                q = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                            }
                        }
                    }
                }
            }
            if (!glue_break) {
                {
                    // §1063
                    r = self.new_param_glue(right_skip_code);
                    { let __v1349 = __av_mem[crate::ix::U((q) as usize)].hh_rh(); __av_mem[crate::ix::U((r) as usize)].set_hh_rh(__v1349); }
                    __av_mem[crate::ix::U((q) as usize)].set_hh_rh(r);
                    q = r;
                }
            }
            // §1057
            if (__av_eqtb[crate::ix::U(((29389i32) - 1) as usize)].int() > 0i32) {
                // §1710
                if (LR_ptr != null) {
                    {
                        s = temp_head;
                        r = __av_mem[crate::ix::U((s) as usize)].hh_rh();
                        while (r != q) {
                            {
                                s = r;
                                r = __av_mem[crate::ix::U((s) as usize)].hh_rh();
                            }
                        }
                        r = LR_ptr;
                        while (r != null) {
                            {
                                self.temp_ptr = self.new_math(0i32, __av_mem[crate::ix::U((r) as usize)].hh_lh());
                                { let __v1350 = self.temp_ptr; __av_mem[crate::ix::U((s) as usize)].set_hh_rh(__v1350); }
                                s = self.temp_ptr;
                                r = __av_mem[crate::ix::U((r) as usize)].hh_rh();
                            }
                        }
                        __av_mem[crate::ix::U((s) as usize)].set_hh_rh(q);
                    }
                }
            }
            // §1064
            r = __av_mem[crate::ix::U((q) as usize)].hh_rh();
            __av_mem[crate::ix::U((q) as usize)].set_hh_rh(null);
            q = __av_mem[crate::ix::U((temp_head) as usize)].hh_rh();
            __av_mem[crate::ix::U((temp_head) as usize)].set_hh_rh(r);
            if (__av_eqtb[crate::ix::U(((29361i32) - 1) as usize)].int() > 0i32) {
                {
                    p = q;
                    p = self.find_protchar_left(p, false);
                    w = self.char_pw(p, left_side);
                    if (w != 0i32) {
                        {
                            k = self.new_margin_kern((w).wrapping_neg(), self.last_leftmost_char, left_side);
                            __av_mem[crate::ix::U((k) as usize)].set_hh_rh(q);
                            q = k;
                        }
                    }
                }
            }
            if (__av_eqtb[crate::ix::U(((26635i32) - 1) as usize)].hh_rh() != zero_glue) {
                {
                    r = self.new_param_glue(left_skip_code);
                    __av_mem[crate::ix::U((r) as usize)].set_hh_rh(q);
                    q = r;
                }
            }
            // §1067
            if (cur_line > self.last_special_line) {
                {
                    cur_width = self.second_width;
                    cur_indent = self.second_indent;
                }
            } else {
                if (__av_eqtb[crate::ix::U(((par_shape_loc) - 1) as usize)].hh_rh() == null) {
                    {
                        cur_width = self.first_width;
                        cur_indent = self.first_indent;
                    }
                } else {
                    {
                        cur_width = __av_mem[crate::ix::U(((__av_eqtb[crate::ix::U(((par_shape_loc) - 1) as usize)].hh_rh()).wrapping_add((2i32).wrapping_mul(cur_line))) as usize)].int();
                        cur_indent = __av_mem[crate::ix::U((((__av_eqtb[crate::ix::U(((par_shape_loc) - 1) as usize)].hh_rh()).wrapping_add((2i32).wrapping_mul(cur_line))).wrapping_sub(1i32)) as usize)].int();
                    }
                }
            }
            self.adjust_tail = adjust_head;
            self.pre_adjust_tail = pre_adjust_head;
            if (__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 0i32) {
                self.just_box = self.hpack(q, cur_width, cal_expand_ratio);
            } else {
                self.just_box = self.hpack(q, cur_width, exactly);
            }
            { let __ix1351 = (self.just_box).wrapping_add(4i32); __av_mem[crate::ix::U((__ix1351) as usize)].set_int(cur_indent); }
            // §1066
            if (__av_eqtb[crate::ix::U(((29933i32) - 1) as usize)].int() != __av_eqtb[crate::ix::U(((29935i32) - 1) as usize)].int()) {
                { let __ix1352 = (self.just_box).wrapping_add(3i32); let __v1353 = __av_eqtb[crate::ix::U(((29933i32) - 1) as usize)].int(); __av_mem[crate::ix::U((__ix1352) as usize)].set_int(__v1353); }
            }
            if (__av_eqtb[crate::ix::U(((29934i32) - 1) as usize)].int() != __av_eqtb[crate::ix::U(((29935i32) - 1) as usize)].int()) {
                { let __ix1354 = (self.just_box).wrapping_add(2i32); let __v1355 = __av_eqtb[crate::ix::U(((29934i32) - 1) as usize)].int(); __av_mem[crate::ix::U((__ix1354) as usize)].set_int(__v1355); }
            }
            if ((__av_eqtb[crate::ix::U(((29931i32) - 1) as usize)].int() != __av_eqtb[crate::ix::U(((29935i32) - 1) as usize)].int()) && (cur_line == (self.cur_list.pg_field).wrapping_add(1i32))) {
                { let __ix1356 = (self.just_box).wrapping_add(3i32); let __v1357 = __av_eqtb[crate::ix::U(((29931i32) - 1) as usize)].int(); __av_mem[crate::ix::U((__ix1356) as usize)].set_int(__v1357); }
            }
            if ((__av_eqtb[crate::ix::U(((29932i32) - 1) as usize)].int() != __av_eqtb[crate::ix::U(((29935i32) - 1) as usize)].int()) && ((cur_line).wrapping_add(1i32) == self.best_line)) {
                { let __ix1358 = (self.just_box).wrapping_add(2i32); let __v1359 = __av_eqtb[crate::ix::U(((29932i32) - 1) as usize)].int(); __av_mem[crate::ix::U((__ix1358) as usize)].set_int(__v1359); }
            }
            if (pre_adjust_head != self.pre_adjust_tail) {
                {
                    { let __ix1360 = self.cur_list.tail_field; let __v1361 = __av_mem[crate::ix::U((pre_adjust_head) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1360) as usize)].set_hh_rh(__v1361); }
                    self.cur_list.tail_field = self.pre_adjust_tail;
                }
            }
            self.pre_adjust_tail = null;
            self.append_to_vlist(self.just_box);
            if (adjust_head != self.adjust_tail) {
                {
                    { let __ix1362 = self.cur_list.tail_field; let __v1363 = __av_mem[crate::ix::U((adjust_head) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1362) as usize)].set_hh_rh(__v1363); }
                    self.cur_list.tail_field = self.adjust_tail;
                }
            }
            self.adjust_tail = null;
            // §1068
            if ((cur_line).wrapping_add(1i32) != self.best_line) {
                {
                    q = __av_eqtb[crate::ix::U(((inter_line_penalties_loc) - 1) as usize)].hh_rh();
                    if (q != null) {
                        {
                            r = cur_line;
                            if (r > __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int()) {
                                r = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int();
                            }
                            pen = __av_mem[crate::ix::U((((q).wrapping_add(r)).wrapping_add(1i32)) as usize)].int();
                        }
                    } else {
                        pen = __av_eqtb[crate::ix::U(((29290i32) - 1) as usize)].int();
                    }
                    q = __av_eqtb[crate::ix::U(((club_penalties_loc) - 1) as usize)].hh_rh();
                    if (q != null) {
                        {
                            r = (cur_line).wrapping_sub(self.cur_list.pg_field);
                            if (r > __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int()) {
                                r = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int();
                            }
                            pen = (pen).wrapping_add(__av_mem[crate::ix::U((((q).wrapping_add(r)).wrapping_add(1i32)) as usize)].int());
                        }
                    } else {
                        if (cur_line == (self.cur_list.pg_field).wrapping_add(1i32)) {
                            pen = (pen).wrapping_add(__av_eqtb[crate::ix::U(((29282i32) - 1) as usize)].int());
                        }
                    }
                    if d {
                        q = __av_eqtb[crate::ix::U(((display_widow_penalties_loc) - 1) as usize)].hh_rh();
                    } else {
                        q = __av_eqtb[crate::ix::U(((widow_penalties_loc) - 1) as usize)].hh_rh();
                    }
                    if (q != null) {
                        {
                            r = ((self.best_line).wrapping_sub(cur_line)).wrapping_sub(1i32);
                            if (r > __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int()) {
                                r = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int();
                            }
                            pen = (pen).wrapping_add(__av_mem[crate::ix::U((((q).wrapping_add(r)).wrapping_add(1i32)) as usize)].int());
                        }
                    } else {
                        if ((cur_line).wrapping_add(2i32) == self.best_line) {
                            if d {
                                pen = (pen).wrapping_add(__av_eqtb[crate::ix::U(((29284i32) - 1) as usize)].int());
                            } else {
                                pen = (pen).wrapping_add(__av_eqtb[crate::ix::U(((29283i32) - 1) as usize)].int());
                            }
                        }
                    }
                    if disc_break {
                        pen = (pen).wrapping_add(__av_eqtb[crate::ix::U(((29285i32) - 1) as usize)].int());
                    }
                    if (pen != 0i32) {
                        {
                            r = self.new_penalty(pen);
                            { let __ix1364 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1364) as usize)].set_hh_rh(r); }
                            self.cur_list.tail_field = r;
                        }
                    }
                }
            }
            // §1054
            cur_line = (cur_line).wrapping_add(1i32);
            self.cur_p = __av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_lh();
            if (self.cur_p != null) {
                if (!post_disc_break) {
                    // §1056
                    {
                        'l_done1_f: {
                            r = temp_head;
                            while true {
                                {
                                    q = __av_mem[crate::ix::U((r) as usize)].hh_rh();
                                    if (q == __av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_rh()) {
                                        break 'l_done1_f;
                                    }
                                    if (q >= self.hi_mem_min) {
                                        break 'l_done1_f;
                                    }
                                    if (__av_mem[crate::ix::U((q) as usize)].hh_b0() < math_node) {
                                        break 'l_done1_f;
                                    }
                                    if (__av_mem[crate::ix::U((q) as usize)].hh_b0() == kern_node) {
                                        if (__av_mem[crate::ix::U((q) as usize)].hh_b1() != explicit) {
                                            break 'l_done1_f;
                                        }
                                    }
                                    r = q;
                                    if (__av_mem[crate::ix::U((q) as usize)].hh_b0() == math_node) {
                                        if (__av_eqtb[crate::ix::U(((29389i32) - 1) as usize)].int() > 0i32) {
                                            // §1709
                                            if (((__av_mem[crate::ix::U((q) as usize)].hh_b1()) % 2) != 0) {
                                                {
                                                    if (LR_ptr != null) {
                                                        if (__av_mem[crate::ix::U((LR_ptr) as usize)].hh_lh() == ((L_code).wrapping_mul((__av_mem[crate::ix::U((q) as usize)].hh_b1() / L_code))).wrapping_add(3i32)) {
                                                            {
                                                                self.temp_ptr = LR_ptr;
                                                                LR_ptr = __av_mem[crate::ix::U((self.temp_ptr) as usize)].hh_rh();
                                                                {
                                                                    { let __ix1365 = self.temp_ptr; let __v1366 = self.avail; __av_mem[crate::ix::U((__ix1365) as usize)].set_hh_rh(__v1366); }
                                                                    self.avail = self.temp_ptr;
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            } else {
                                                {
                                                    self.temp_ptr = self.get_avail();
                                                    { let __ix1367 = self.temp_ptr; let __v1368 = ((L_code).wrapping_mul((__av_mem[crate::ix::U((q) as usize)].hh_b1() / L_code))).wrapping_add(3i32); __av_mem[crate::ix::U((__ix1367) as usize)].set_hh_lh(__v1368); }
                                                    { let __ix1369 = self.temp_ptr; __av_mem[crate::ix::U((__ix1369) as usize)].set_hh_rh(LR_ptr); }
                                                    LR_ptr = self.temp_ptr;
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        // §1056
                        if (r != temp_head) {
                            {
                                __av_mem[crate::ix::U((r) as usize)].set_hh_rh(null);
                                self.flush_node_list(__av_mem[crate::ix::U((temp_head) as usize)].hh_rh());
                                __av_mem[crate::ix::U((temp_head) as usize)].set_hh_rh(q);
                            }
                        }
                    }
                }
            }
            if (self.cur_p == null) { break; }
        }
        // §1054
        if ((cur_line != self.best_line) || (__av_mem[crate::ix::U((temp_head) as usize)].hh_rh() != null)) {
            self.confusion(1366i32);
        }
        self.cur_list.pg_field = (self.best_line).wrapping_sub(1i32);
        self.cur_list.eTeX_aux_field = LR_ptr;
    }

    /// @<Declare the function called `reconstitute`
    // §1084
    pub fn reconstitute(&mut self, mut j: small_number, mut n: small_number, mut bchar: halfword, mut hchar: halfword) -> small_number {
        let mut reconstitute: small_number = 0;
        let mut p: halfword = 0; // §1084
        let mut t: halfword = 0; // §1084
        let mut q: four_quarters = four_quarters::default(); // §1084
        let mut cur_rh: halfword = 0; // §1084
        let mut test_char: halfword = 0; // §1084
        let mut w: scaled = 0; // §1084
        let mut k: font_index = 0; // §1084
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        // goto labels: continue, done
        let mut __goto_1: i32 = 0;
        'l_dispatch_1: loop {
            if __goto_1 <= 0 {
                self.hyphen_passed = 0i32;
                t = hold_head;
                w = 0i32;
                __av_mem[crate::ix::U((hold_head) as usize)].set_hh_rh(null);
                // §1086
                self.cur_l = (*self.hu.at::<64>(crate::ix::U((j) as usize)));
                self.cur_q = t;
                if (j == 0i32) {
                    {
                        self.ligature_present = self.init_lig;
                        p = self.init_list;
                        if self.ligature_present {
                            self.lft_hit = self.init_lft;
                        }
                        while (p > null) {
                            {
                                {
                                    { let __v1370 = self.get_avail(); __av_mem[crate::ix::U((t) as usize)].set_hh_rh(__v1370); }
                                    t = __av_mem[crate::ix::U((t) as usize)].hh_rh();
                                    { let __v1371 = self.hf; __av_mem[crate::ix::U((t) as usize)].set_hh_b0(__v1371); }
                                    { let __v1372 = __av_mem[crate::ix::U((p) as usize)].hh_b1(); __av_mem[crate::ix::U((t) as usize)].set_hh_b1(__v1372); }
                                }
                                p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                            }
                        }
                    }
                } else {
                    if (self.cur_l < non_char) {
                        {
                            { let __v1373 = self.get_avail(); __av_mem[crate::ix::U((t) as usize)].set_hh_rh(__v1373); }
                            t = __av_mem[crate::ix::U((t) as usize)].hh_rh();
                            { let __v1374 = self.hf; __av_mem[crate::ix::U((t) as usize)].set_hh_b0(__v1374); }
                            { let __v1375 = self.cur_l; __av_mem[crate::ix::U((t) as usize)].set_hh_b1(__v1375); }
                        }
                    }
                }
                self.lig_stack = null;
                {
                    if (j < n) {
                        self.cur_r = (*self.hu.at::<64>(crate::ix::U(((j).wrapping_add(1i32)) as usize)));
                    } else {
                        self.cur_r = bchar;
                    }
                    if ((((*self.hyf.at::<65>(crate::ix::U((j) as usize)))) % 2) != 0) {
                        cur_rh = hchar;
                    } else {
                        cur_rh = non_char;
                    }
                }
            }
            if __goto_1 <= 1 { // continue
                // §1084
                if (self.cur_l == non_char) {
                    // §1087
                    {
                        k = (*self.bchar_label.at::<9001>(crate::ix::U((self.hf) as usize)));
                        if (k == non_address) {
                            { __goto_1 = 2; continue 'l_dispatch_1; }
                        } else {
                            q = (*self.font_info.at::<8000001>(crate::ix::U((k) as usize))).qqqq();
                        }
                    }
                } else {
                    {
                        q = { let __s1376 = (((*self.char_base.at::<9001>(crate::ix::U((self.hf) as usize)))).wrapping_add(self.effective_char(true, self.hf, self.cur_l))) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1376))) }.qqqq();
                        if ((q.b2() % 4i32) != lig_tag) {
                            { __goto_1 = 2; continue 'l_dispatch_1; }
                        }
                        k = ((*self.lig_kern_base.at::<9001>(crate::ix::U((self.hf) as usize)))).wrapping_add(q.b3());
                        q = (*self.font_info.at::<8000001>(crate::ix::U((k) as usize))).qqqq();
                        if (q.b0() > stop_flag) {
                            {
                                k = (((((*self.lig_kern_base.at::<9001>(crate::ix::U((self.hf) as usize)))).wrapping_add((256i32).wrapping_mul(q.b2()))).wrapping_add(q.b3())).wrapping_add(32768i32)).wrapping_sub((256i32).wrapping_mul(128i32));
                                q = (*self.font_info.at::<8000001>(crate::ix::U((k) as usize))).qqqq();
                            }
                        }
                    }
                }
                if (cur_rh < non_char) {
                    test_char = cur_rh;
                } else {
                    test_char = self.cur_r;
                }
                while true {
                    {
                        if (q.b1() == test_char) {
                            if (q.b0() <= stop_flag) {
                                if (cur_rh < non_char) {
                                    {
                                        self.hyphen_passed = j;
                                        hchar = non_char;
                                        cur_rh = non_char;
                                        { __goto_1 = 1; continue 'l_dispatch_1; }
                                    }
                                } else {
                                    {
                                        if (hchar < non_char) {
                                            if ((((*self.hyf.at::<65>(crate::ix::U((j) as usize)))) % 2) != 0) {
                                                {
                                                    self.hyphen_passed = j;
                                                    hchar = non_char;
                                                }
                                            }
                                        }
                                        if (q.b2() < kern_flag) {
                                            // §1089
                                            {
                                                if (self.cur_l == non_char) {
                                                    self.lft_hit = true;
                                                }
                                                if (j == n) {
                                                    if (self.lig_stack == null) {
                                                        self.rt_hit = true;
                                                    }
                                                }
                                                {
                                                    if (self.interrupt != 0i32) {
                                                        self.pause_for_instructions();
                                                    }
                                                }
                                                match q.b2() {
                                                    1 | 5 => {
                                                        {
                                                            self.cur_l = q.b3();
                                                            self.ligature_present = true;
                                                        }
                                                    }
                                                    2 | 6 => {
                                                        {
                                                            self.cur_r = q.b3();
                                                            if (self.lig_stack > null) {
                                                                { let __ix1377 = self.lig_stack; let __v1378 = self.cur_r; __av_mem[crate::ix::U((__ix1377) as usize)].set_hh_b1(__v1378); }
                                                            } else {
                                                                {
                                                                    self.lig_stack = self.new_lig_item(self.cur_r);
                                                                    if (j == n) {
                                                                        bchar = non_char;
                                                                    } else {
                                                                        {
                                                                            p = self.get_avail();
                                                                            { let __ix1379 = (self.lig_stack).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1379) as usize)].set_hh_rh(p); }
                                                                            { let __v1380 = (*self.hu.at::<64>(crate::ix::U(((j).wrapping_add(1i32)) as usize))); __av_mem[crate::ix::U((p) as usize)].set_hh_b1(__v1380); }
                                                                            { let __v1381 = self.hf; __av_mem[crate::ix::U((p) as usize)].set_hh_b0(__v1381); }
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                    3 => {
                                                        {
                                                            self.cur_r = q.b3();
                                                            p = self.lig_stack;
                                                            self.lig_stack = self.new_lig_item(self.cur_r);
                                                            { let __ix1382 = self.lig_stack; __av_mem[crate::ix::U((__ix1382) as usize)].set_hh_rh(p); }
                                                        }
                                                    }
                                                    7 | 11 => {
                                                        {
                                                            if self.ligature_present {
                                                                {
                                                                    p = self.new_ligature(self.hf, self.cur_l, __av_mem[crate::ix::U((self.cur_q) as usize)].hh_rh());
                                                                    if self.lft_hit {
                                                                        {
                                                                            __av_mem[crate::ix::U((p) as usize)].set_hh_b1(2i32);
                                                                            self.lft_hit = false;
                                                                        }
                                                                    }
                                                                    if false {
                                                                        if (self.lig_stack == null) {
                                                                            {
                                                                                { let __v1383 = (__av_mem[crate::ix::U((p) as usize)].hh_b1()).wrapping_add(1i32); __av_mem[crate::ix::U((p) as usize)].set_hh_b1(__v1383); }
                                                                                self.rt_hit = false;
                                                                            }
                                                                        }
                                                                    }
                                                                    { let __ix1384 = self.cur_q; __av_mem[crate::ix::U((__ix1384) as usize)].set_hh_rh(p); }
                                                                    t = p;
                                                                    self.ligature_present = false;
                                                                }
                                                            }
                                                            self.cur_q = t;
                                                            self.cur_l = q.b3();
                                                            self.ligature_present = true;
                                                        }
                                                    }
                                                    _ => {
                                                        {
                                                            self.cur_l = q.b3();
                                                            self.ligature_present = true;
                                                            if (self.lig_stack > null) {
                                                                {
                                                                    if (__av_mem[crate::ix::U(((self.lig_stack).wrapping_add(1i32)) as usize)].hh_rh() > null) {
                                                                        {
                                                                            { let __v1385 = __av_mem[crate::ix::U(((self.lig_stack).wrapping_add(1i32)) as usize)].hh_rh(); __av_mem[crate::ix::U((t) as usize)].set_hh_rh(__v1385); }
                                                                            t = __av_mem[crate::ix::U((t) as usize)].hh_rh();
                                                                            j = (j).wrapping_add(1i32);
                                                                        }
                                                                    }
                                                                    p = self.lig_stack;
                                                                    self.lig_stack = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                                                                    self.free_node(p, small_node_size);
                                                                    if (self.lig_stack == null) {
                                                                        {
                                                                            if (j < n) {
                                                                                self.cur_r = (*self.hu.at::<64>(crate::ix::U(((j).wrapping_add(1i32)) as usize)));
                                                                            } else {
                                                                                self.cur_r = bchar;
                                                                            }
                                                                            if ((((*self.hyf.at::<65>(crate::ix::U((j) as usize)))) % 2) != 0) {
                                                                                cur_rh = hchar;
                                                                            } else {
                                                                                cur_rh = non_char;
                                                                            }
                                                                        }
                                                                    } else {
                                                                        self.cur_r = __av_mem[crate::ix::U((self.lig_stack) as usize)].hh_b1();
                                                                    }
                                                                }
                                                            } else {
                                                                if (j == n) {
                                                                    { __goto_1 = 2; continue 'l_dispatch_1; }
                                                                } else {
                                                                    {
                                                                        {
                                                                            { let __v1386 = self.get_avail(); __av_mem[crate::ix::U((t) as usize)].set_hh_rh(__v1386); }
                                                                            t = __av_mem[crate::ix::U((t) as usize)].hh_rh();
                                                                            { let __v1387 = self.hf; __av_mem[crate::ix::U((t) as usize)].set_hh_b0(__v1387); }
                                                                            { let __v1388 = self.cur_r; __av_mem[crate::ix::U((t) as usize)].set_hh_b1(__v1388); }
                                                                        }
                                                                        j = (j).wrapping_add(1i32);
                                                                        {
                                                                            if (j < n) {
                                                                                self.cur_r = (*self.hu.at::<64>(crate::ix::U(((j).wrapping_add(1i32)) as usize)));
                                                                            } else {
                                                                                self.cur_r = bchar;
                                                                            }
                                                                            if ((((*self.hyf.at::<65>(crate::ix::U((j) as usize)))) % 2) != 0) {
                                                                                cur_rh = hchar;
                                                                            } else {
                                                                                cur_rh = non_char;
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                                if (q.b2() > 4i32) {
                                                    if (q.b2() != 7i32) {
                                                        { __goto_1 = 2; continue 'l_dispatch_1; }
                                                    }
                                                }
                                                { __goto_1 = 1; continue 'l_dispatch_1; }
                                            }
                                        }
                                        // §1087
                                        w = (*self.font_info.at::<8000001>(crate::ix::U(((((*self.kern_base.at::<9001>(crate::ix::U((self.hf) as usize)))).wrapping_add((256i32).wrapping_mul(q.b2()))).wrapping_add(q.b3())) as usize))).int();
                                        { __goto_1 = 2; continue 'l_dispatch_1; }
                                    }
                                }
                            }
                        }
                        if (q.b0() >= stop_flag) {
                            if (cur_rh == non_char) {
                                { __goto_1 = 2; continue 'l_dispatch_1; }
                            } else {
                                {
                                    cur_rh = non_char;
                                    { __goto_1 = 1; continue 'l_dispatch_1; }
                                }
                            }
                        }
                        k = ((k).wrapping_add(q.b0())).wrapping_add(1i32);
                        q = (*self.font_info.at::<8000001>(crate::ix::U((k) as usize))).qqqq();
                    }
                }
            }
            if __goto_1 <= 2 { // done
                // §1088
                if self.ligature_present {
                    {
                        p = self.new_ligature(self.hf, self.cur_l, __av_mem[crate::ix::U((self.cur_q) as usize)].hh_rh());
                        if self.lft_hit {
                            {
                                __av_mem[crate::ix::U((p) as usize)].set_hh_b1(2i32);
                                self.lft_hit = false;
                            }
                        }
                        if self.rt_hit {
                            if (self.lig_stack == null) {
                                {
                                    { let __v1389 = (__av_mem[crate::ix::U((p) as usize)].hh_b1()).wrapping_add(1i32); __av_mem[crate::ix::U((p) as usize)].set_hh_b1(__v1389); }
                                    self.rt_hit = false;
                                }
                            }
                        }
                        { let __ix1390 = self.cur_q; __av_mem[crate::ix::U((__ix1390) as usize)].set_hh_rh(p); }
                        t = p;
                        self.ligature_present = false;
                    }
                }
                if (w != 0i32) {
                    {
                        { let __v1391 = self.new_kern(w); __av_mem[crate::ix::U((t) as usize)].set_hh_rh(__v1391); }
                        t = __av_mem[crate::ix::U((t) as usize)].hh_rh();
                        w = 0i32;
                        __av_mem[crate::ix::U(((t).wrapping_add(2i32)) as usize)].set_int(0i32);
                    }
                }
                if (self.lig_stack > null) {
                    {
                        self.cur_q = t;
                        self.cur_l = __av_mem[crate::ix::U((self.lig_stack) as usize)].hh_b1();
                        self.ligature_present = true;
                        {
                            if (__av_mem[crate::ix::U(((self.lig_stack).wrapping_add(1i32)) as usize)].hh_rh() > null) {
                                {
                                    { let __v1392 = __av_mem[crate::ix::U(((self.lig_stack).wrapping_add(1i32)) as usize)].hh_rh(); __av_mem[crate::ix::U((t) as usize)].set_hh_rh(__v1392); }
                                    t = __av_mem[crate::ix::U((t) as usize)].hh_rh();
                                    j = (j).wrapping_add(1i32);
                                }
                            }
                            p = self.lig_stack;
                            self.lig_stack = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                            self.free_node(p, small_node_size);
                            if (self.lig_stack == null) {
                                {
                                    if (j < n) {
                                        self.cur_r = (*self.hu.at::<64>(crate::ix::U(((j).wrapping_add(1i32)) as usize)));
                                    } else {
                                        self.cur_r = bchar;
                                    }
                                    if ((((*self.hyf.at::<65>(crate::ix::U((j) as usize)))) % 2) != 0) {
                                        cur_rh = hchar;
                                    } else {
                                        cur_rh = non_char;
                                    }
                                }
                            } else {
                                self.cur_r = __av_mem[crate::ix::U((self.lig_stack) as usize)].hh_b1();
                            }
                        }
                        { __goto_1 = 1; continue 'l_dispatch_1; }
                    }
                }
                // §1084
                reconstitute = j;
            }
            break 'l_dispatch_1;
        }
        reconstitute
    }

    /// @<Declare subprocedures for `line_break`
    // §1073
    pub fn hyphenate(&mut self) {
        let mut i: i32 = 0; // §1079
        let mut j: i32 = 0; // §1079
        let mut l: i32 = 0; // §1079
        let mut q: halfword = 0; // §1079
        let mut r: halfword = 0; // §1079
        let mut s: halfword = 0; // §1079
        let mut bchar: halfword = 0; // §1079
        let mut major_tail: halfword = 0; // §1090
        let mut minor_tail: halfword = 0; // §1090
        let mut c: ASCII_code = 0; // §1090
        let mut c_loc: i32 = 0; // §1090
        let mut r_count: i32 = 0; // §1090
        let mut hyf_node: halfword = 0; // §1090
        let mut z: trie_pointer = 0; // §1100
        let mut v: i32 = 0; // §1100
        let mut h: hyph_pointer = 0; // §1107
        let mut k: str_number = 0; // §1107
        let mut u: pool_pointer = 0; // §1107
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            'l_common_ending_f: {
                'l_found2_f: {
                    'l_found1_f: {
                        'l_found_f: {
                            'l_not_found_f: {
                                // §1101
                                {
                                    let __for_end_8 = self.hn;
                                    j = 0i32;
                                    while j <= __for_end_8 {
                                        self.hyf[crate::ix::U((j) as usize)] = 0i32;
                                        j = j.wrapping_add(1);
                                    }
                                }
                                // §1108
                                h = (*self.hc.at::<66>(crate::ix::U((1i32) as usize)));
                                self.hn = (self.hn).wrapping_add(1i32);
                                { let __ix1393 = self.hn; let __v1394 = self.cur_lang; self.hc[crate::ix::U((__ix1393) as usize)] = __v1394; }
                                {
                                    let __for_end_8 = self.hn;
                                    j = 2i32;
                                    while j <= __for_end_8 {
                                        h = (((h).wrapping_add(h)).wrapping_add((*self.hc.at::<66>(crate::ix::U((j) as usize)))) % hyph_size);
                                        j = j.wrapping_add(1);
                                    }
                                }
                                while true {
                                    {
                                        'l_done_f: {
                                            // §1109
                                            k = (*self.hyph_word.at::<8192>(crate::ix::U((h) as usize)));
                                            if (k == 0i32) {
                                                break 'l_not_found_f;
                                            }
                                            if (((*self.str_start.at::<500001>(crate::ix::U(((k).wrapping_add(1i32)) as usize)))).wrapping_sub((*self.str_start.at::<500001>(crate::ix::U((k) as usize)))) < self.hn) {
                                                break 'l_not_found_f;
                                            }
                                            if (((*self.str_start.at::<500001>(crate::ix::U(((k).wrapping_add(1i32)) as usize)))).wrapping_sub((*self.str_start.at::<500001>(crate::ix::U((k) as usize)))) == self.hn) {
                                                {
                                                    j = 1i32;
                                                    u = (*self.str_start.at::<500001>(crate::ix::U((k) as usize)));
                                                    loop {
                                                        if ((*self.str_pool.at::<6250001>(crate::ix::U((u) as usize))) < (*self.hc.at::<66>(crate::ix::U((j) as usize)))) {
                                                            break 'l_not_found_f;
                                                        }
                                                        if ((*self.str_pool.at::<6250001>(crate::ix::U((u) as usize))) > (*self.hc.at::<66>(crate::ix::U((j) as usize)))) {
                                                            break 'l_done_f;
                                                        }
                                                        j = (j).wrapping_add(1i32);
                                                        u = (u).wrapping_add(1i32);
                                                        if (j > self.hn) { break; }
                                                    }
                                                    // §1110
                                                    s = (*self.hyph_list.at::<8192>(crate::ix::U((h) as usize)));
                                                    while (s != null) {
                                                        {
                                                            self.hyf[crate::ix::U((__av_mem[crate::ix::U((s) as usize)].hh_lh()) as usize)] = 1i32;
                                                            s = __av_mem[crate::ix::U((s) as usize)].hh_rh();
                                                        }
                                                    }
                                                    // §1109
                                                    self.hn = (self.hn).wrapping_sub(1i32);
                                                    break 'l_found_f;
                                                }
                                            }
                                        }
                                        // §1108
                                        if (h > 0i32) {
                                            h = (h).wrapping_sub(1i32);
                                        } else {
                                            h = hyph_size;
                                        }
                                    }
                                }
                            }
                            self.hn = (self.hn).wrapping_sub(1i32);
                            // §1101
                            if ((*self.trie.at::<1100001>(crate::ix::U(((self.cur_lang).wrapping_add(1i32)) as usize))).b1() != self.cur_lang) {
                                break 'l_exit_f;
                            }
                            self.hc[crate::ix::U((0i32) as usize)] = 0i32;
                            self.hc[crate::ix::U(((self.hn).wrapping_add(1i32)) as usize)] = 0i32;
                            self.hc[crate::ix::U(((self.hn).wrapping_add(2i32)) as usize)] = 256i32;
                            {
                                let __for_end_7 = ((self.hn).wrapping_sub(self.r_hyf)).wrapping_add(1i32);
                                j = 0i32;
                                while j <= __for_end_7 {
                                    {
                                        z = ((*self.trie.at::<1100001>(crate::ix::U(((self.cur_lang).wrapping_add(1i32)) as usize))).rh()).wrapping_add((*self.hc.at::<66>(crate::ix::U((j) as usize))));
                                        l = j;
                                        while ((*self.hc.at::<66>(crate::ix::U((l) as usize))) == (*self.trie.at::<1100001>(crate::ix::U((z) as usize))).b1()) {
                                            {
                                                if ((*self.trie.at::<1100001>(crate::ix::U((z) as usize))).b0() != min_quarterword) {
                                                    // §1102
                                                    {
                                                        v = (*self.trie.at::<1100001>(crate::ix::U((z) as usize))).b0();
                                                        loop {
                                                            v = (v).wrapping_add((*self.op_start.at::<256>(crate::ix::U((self.cur_lang) as usize))));
                                                            i = (l).wrapping_sub((*self.hyf_distance.at::<35111>(crate::ix::U(((v) - 1) as usize))));
                                                            if ((*self.hyf_num.at::<35111>(crate::ix::U(((v) - 1) as usize))) > (*self.hyf.at::<65>(crate::ix::U((i) as usize)))) {
                                                                { let __v1395 = (*self.hyf_num.at::<35111>(crate::ix::U(((v) - 1) as usize))); self.hyf[crate::ix::U((i) as usize)] = __v1395; }
                                                            }
                                                            v = (*self.hyf_next.at::<35111>(crate::ix::U(((v) - 1) as usize)));
                                                            if (v == min_quarterword) { break; }
                                                        }
                                                    }
                                                }
                                                // §1101
                                                l = (l).wrapping_add(1i32);
                                                z = ((*self.trie.at::<1100001>(crate::ix::U((z) as usize))).rh()).wrapping_add((*self.hc.at::<66>(crate::ix::U((l) as usize))));
                                            }
                                        }
                                    }
                                    j = j.wrapping_add(1);
                                }
                            }
                        }
                        {
                            let __for_end_6 = (self.l_hyf).wrapping_sub(1i32);
                            j = 0i32;
                            while j <= __for_end_6 {
                                self.hyf[crate::ix::U((j) as usize)] = 0i32;
                                j = j.wrapping_add(1);
                            }
                        }
                        {
                            let __for_end_6 = (self.r_hyf).wrapping_sub(1i32);
                            j = 0i32;
                            while j <= __for_end_6 {
                                self.hyf[crate::ix::U(((self.hn).wrapping_sub(j)) as usize)] = 0i32;
                                j = j.wrapping_add(1);
                            }
                        }
                        // §1080
                        {
                            let __for_end_6 = (self.hn).wrapping_sub(self.r_hyf);
                            j = self.l_hyf;
                            while j <= __for_end_6 {
                                if ((((*self.hyf.at::<65>(crate::ix::U((j) as usize)))) % 2) != 0) {
                                    break 'l_found1_f;
                                }
                                j = j.wrapping_add(1);
                            }
                        }
                        break 'l_exit_f;
                    }
                    // §1081
                    q = __av_mem[crate::ix::U((self.hb) as usize)].hh_rh();
                    { let __ix1396 = self.hb; __av_mem[crate::ix::U((__ix1396) as usize)].set_hh_rh(null); }
                    r = __av_mem[crate::ix::U((self.ha) as usize)].hh_rh();
                    { let __ix1397 = self.ha; __av_mem[crate::ix::U((__ix1397) as usize)].set_hh_rh(null); }
                    bchar = self.hyf_bchar;
                    if (self.ha >= self.hi_mem_min) {
                        if (__av_mem[crate::ix::U((self.ha) as usize)].hh_b0() != self.hf) {
                            break 'l_found2_f;
                        } else {
                            {
                                self.init_list = self.ha;
                                self.init_lig = false;
                                { let __v1398 = __av_mem[crate::ix::U((self.ha) as usize)].hh_b1(); self.hu[crate::ix::U((0i32) as usize)] = __v1398; }
                            }
                        }
                    } else {
                        if (__av_mem[crate::ix::U((self.ha) as usize)].hh_b0() == ligature_node) {
                            if (__av_mem[crate::ix::U(((self.ha).wrapping_add(1i32)) as usize)].hh_b0() != self.hf) {
                                break 'l_found2_f;
                            } else {
                                {
                                    self.init_list = __av_mem[crate::ix::U(((self.ha).wrapping_add(1i32)) as usize)].hh_rh();
                                    self.init_lig = true;
                                    self.init_lft = (__av_mem[crate::ix::U((self.ha) as usize)].hh_b1() > 1i32);
                                    { let __v1399 = __av_mem[crate::ix::U(((self.ha).wrapping_add(1i32)) as usize)].hh_b1(); self.hu[crate::ix::U((0i32) as usize)] = __v1399; }
                                    if (self.init_list == null) {
                                        if self.init_lft {
                                            {
                                                self.hu[crate::ix::U((0i32) as usize)] = 256i32;
                                                self.init_lig = false;
                                            }
                                        }
                                    }
                                    self.free_node(self.ha, small_node_size);
                                }
                            }
                        } else {
                            {
                                if (!(r >= self.hi_mem_min)) {
                                    if (__av_mem[crate::ix::U((r) as usize)].hh_b0() == ligature_node) {
                                        if (__av_mem[crate::ix::U((r) as usize)].hh_b1() > 1i32) {
                                            break 'l_found2_f;
                                        }
                                    }
                                }
                                j = 1i32;
                                s = self.ha;
                                self.init_list = null;
                                break 'l_common_ending_f;
                            }
                        }
                    }
                    s = self.cur_p;
                    while (__av_mem[crate::ix::U((s) as usize)].hh_rh() != self.ha) {
                        s = __av_mem[crate::ix::U((s) as usize)].hh_rh();
                    }
                    j = 0i32;
                    break 'l_common_ending_f;
                }
                s = self.ha;
                j = 0i32;
                self.hu[crate::ix::U((0i32) as usize)] = 256i32;
                self.init_lig = false;
                self.init_list = null;
            }
            self.flush_node_list(r);
            // §1091
            loop {
                l = j;
                j = (self.reconstitute(j, self.hn, bchar, self.hyf_char)).wrapping_add(1i32);
                if (self.hyphen_passed == 0i32) {
                    {
                        { let __v1400 = __av_mem[crate::ix::U((hold_head) as usize)].hh_rh(); __av_mem[crate::ix::U((s) as usize)].set_hh_rh(__v1400); }
                        while (__av_mem[crate::ix::U((s) as usize)].hh_rh() > null) {
                            s = __av_mem[crate::ix::U((s) as usize)].hh_rh();
                        }
                        if ((((*self.hyf.at::<65>(crate::ix::U(((j).wrapping_sub(1i32)) as usize)))) % 2) != 0) {
                            {
                                l = j;
                                self.hyphen_passed = (j).wrapping_sub(1i32);
                                __av_mem[crate::ix::U((hold_head) as usize)].set_hh_rh(null);
                            }
                        }
                    }
                }
                if (self.hyphen_passed > 0i32) {
                    // §1092
                    loop {
                        r = self.get_node(small_node_size);
                        { let __v1401 = __av_mem[crate::ix::U((hold_head) as usize)].hh_rh(); __av_mem[crate::ix::U((r) as usize)].set_hh_rh(__v1401); }
                        __av_mem[crate::ix::U((r) as usize)].set_hh_b0(disc_node);
                        major_tail = r;
                        r_count = 0i32;
                        while (__av_mem[crate::ix::U((major_tail) as usize)].hh_rh() > null) {
                            {
                                major_tail = __av_mem[crate::ix::U((major_tail) as usize)].hh_rh();
                                r_count = (r_count).wrapping_add(1i32);
                            }
                        }
                        i = self.hyphen_passed;
                        self.hyf[crate::ix::U((i) as usize)] = 0i32;
                        // §1093
                        minor_tail = null;
                        __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].set_hh_lh(null);
                        hyf_node = self.new_character(self.hf, self.hyf_char);
                        if (hyf_node != null) {
                            {
                                i = (i).wrapping_add(1i32);
                                c = (*self.hu.at::<64>(crate::ix::U((i) as usize)));
                                { let __v1402 = self.hyf_char; self.hu[crate::ix::U((i) as usize)] = __v1402; }
                                {
                                    { let __v1403 = self.avail; __av_mem[crate::ix::U((hyf_node) as usize)].set_hh_rh(__v1403); }
                                    self.avail = hyf_node;
                                }
                            }
                        }
                        while (l <= i) {
                            {
                                l = (self.reconstitute(l, i, (*self.font_bchar.at::<9001>(crate::ix::U((self.hf) as usize))), non_char)).wrapping_add(1i32);
                                if (__av_mem[crate::ix::U((hold_head) as usize)].hh_rh() > null) {
                                    {
                                        if (minor_tail == null) {
                                            { let __v1404 = __av_mem[crate::ix::U((hold_head) as usize)].hh_rh(); __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].set_hh_lh(__v1404); }
                                        } else {
                                            { let __v1405 = __av_mem[crate::ix::U((hold_head) as usize)].hh_rh(); __av_mem[crate::ix::U((minor_tail) as usize)].set_hh_rh(__v1405); }
                                        }
                                        minor_tail = __av_mem[crate::ix::U((hold_head) as usize)].hh_rh();
                                        while (__av_mem[crate::ix::U((minor_tail) as usize)].hh_rh() > null) {
                                            minor_tail = __av_mem[crate::ix::U((minor_tail) as usize)].hh_rh();
                                        }
                                    }
                                }
                            }
                        }
                        if (hyf_node != null) {
                            {
                                self.hu[crate::ix::U((i) as usize)] = c;
                                l = i;
                                i = (i).wrapping_sub(1i32);
                            }
                        }
                        // §1094
                        minor_tail = null;
                        __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].set_hh_rh(null);
                        c_loc = 0i32;
                        if ((*self.bchar_label.at::<9001>(crate::ix::U((self.hf) as usize))) != non_address) {
                            {
                                l = (l).wrapping_sub(1i32);
                                c = (*self.hu.at::<64>(crate::ix::U((l) as usize)));
                                c_loc = l;
                                self.hu[crate::ix::U((l) as usize)] = 256i32;
                            }
                        }
                        while (l < j) {
                            {
                                loop {
                                    l = (self.reconstitute(l, self.hn, bchar, non_char)).wrapping_add(1i32);
                                    if (c_loc > 0i32) {
                                        {
                                            self.hu[crate::ix::U((c_loc) as usize)] = c;
                                            c_loc = 0i32;
                                        }
                                    }
                                    if (__av_mem[crate::ix::U((hold_head) as usize)].hh_rh() > null) {
                                        {
                                            if (minor_tail == null) {
                                                { let __v1406 = __av_mem[crate::ix::U((hold_head) as usize)].hh_rh(); __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].set_hh_rh(__v1406); }
                                            } else {
                                                { let __v1407 = __av_mem[crate::ix::U((hold_head) as usize)].hh_rh(); __av_mem[crate::ix::U((minor_tail) as usize)].set_hh_rh(__v1407); }
                                            }
                                            minor_tail = __av_mem[crate::ix::U((hold_head) as usize)].hh_rh();
                                            while (__av_mem[crate::ix::U((minor_tail) as usize)].hh_rh() > null) {
                                                minor_tail = __av_mem[crate::ix::U((minor_tail) as usize)].hh_rh();
                                            }
                                        }
                                    }
                                    if (l >= j) { break; }
                                }
                                while (l > j) {
                                    // §1095
                                    {
                                        j = (self.reconstitute(j, self.hn, bchar, non_char)).wrapping_add(1i32);
                                        { let __v1408 = __av_mem[crate::ix::U((hold_head) as usize)].hh_rh(); __av_mem[crate::ix::U((major_tail) as usize)].set_hh_rh(__v1408); }
                                        while (__av_mem[crate::ix::U((major_tail) as usize)].hh_rh() > null) {
                                            {
                                                major_tail = __av_mem[crate::ix::U((major_tail) as usize)].hh_rh();
                                                r_count = (r_count).wrapping_add(1i32);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        // §1096
                        if (r_count > 127i32) {
                            {
                                { let __v1409 = __av_mem[crate::ix::U((r) as usize)].hh_rh(); __av_mem[crate::ix::U((s) as usize)].set_hh_rh(__v1409); }
                                __av_mem[crate::ix::U((r) as usize)].set_hh_rh(null);
                                self.flush_node_list(r);
                            }
                        } else {
                            {
                                __av_mem[crate::ix::U((s) as usize)].set_hh_rh(r);
                                __av_mem[crate::ix::U((r) as usize)].set_hh_b1(r_count);
                            }
                        }
                        s = major_tail;
                        // §1092
                        self.hyphen_passed = (j).wrapping_sub(1i32);
                        __av_mem[crate::ix::U((hold_head) as usize)].set_hh_rh(null);
                        if (!((((*self.hyf.at::<65>(crate::ix::U(((j).wrapping_sub(1i32)) as usize)))) % 2) != 0)) { break; }
                    }
                }
                if (j > self.hn) { break; }
            }
            // §1091
            __av_mem[crate::ix::U((s) as usize)].set_hh_rh(q);
            // §1081
            self.flush_list(self.init_list);
        }
        // §1073
    }

    /// It's tempting to remove the `overflow` stops in the following procedure;
    /// `new_trie_op` could return `min_quarterword` (thereby simply ignoring
    /// part of a hyphenation pattern) instead of aborting the job. However, that would
    /// lead to different hyphenation results on different installations of \TeX\
    /// using the same patterns. The `overflow` stops are necessary for portability
    /// of patterns.
    /// @<Declare procedures for preprocessing hyph...
    // §1122
    pub fn new_trie_op(&mut self, mut d: small_number, mut n: small_number, mut v: quarterword) -> quarterword {
        let mut new_trie_op: quarterword = 0;
        let mut h: i32 = 0; // §1122
        let mut u: quarterword = 0; // §1122
        let mut l: i32 = 0; // §1122
        'l_exit_f: {
            h = (((((((((n).wrapping_add((313i32).wrapping_mul(d))).wrapping_add((361i32).wrapping_mul(v))).wrapping_add((1009i32).wrapping_mul(self.cur_lang))) as i64).abs()) % (((trie_op_size).wrapping_add(trie_op_size)) as i64)) as i32)).wrapping_sub(trie_op_size);
            while true {
                {
                    l = (*self.trie_op_hash.at::<70223>(crate::ix::U(((h) + 35111) as usize)));
                    if (l == 0i32) {
                        {
                            if (self.trie_op_ptr == trie_op_size) {
                                self.overflow(1376i32, trie_op_size);
                            }
                            u = (*self.trie_used.at::<256>(crate::ix::U((self.cur_lang) as usize)));
                            if (u == max_trie_op) {
                                self.overflow(1377i32, 65535i32);
                            }
                            self.trie_op_ptr = (self.trie_op_ptr).wrapping_add(1i32);
                            u = (u).wrapping_add(1i32);
                            self.trie_used[crate::ix::U((self.cur_lang) as usize)] = u;
                            self.hyf_distance[crate::ix::U(((self.trie_op_ptr) - 1) as usize)] = d;
                            self.hyf_num[crate::ix::U(((self.trie_op_ptr) - 1) as usize)] = n;
                            self.hyf_next[crate::ix::U(((self.trie_op_ptr) - 1) as usize)] = v;
                            { let __ix1410 = self.trie_op_ptr; let __v1411 = self.cur_lang; self.trie_op_lang[crate::ix::U(((__ix1410) - 1) as usize)] = __v1411; }
                            { let __v1412 = self.trie_op_ptr; self.trie_op_hash[crate::ix::U(((h) + 35111) as usize)] = __v1412; }
                            self.trie_op_val[crate::ix::U(((self.trie_op_ptr) - 1) as usize)] = u;
                            new_trie_op = u;
                            break 'l_exit_f;
                        }
                    }
                    if (((((*self.hyf_distance.at::<35111>(crate::ix::U(((l) - 1) as usize))) == d) && ((*self.hyf_num.at::<35111>(crate::ix::U(((l) - 1) as usize))) == n)) && ((*self.hyf_next.at::<35111>(crate::ix::U(((l) - 1) as usize))) == v)) && ((*self.trie_op_lang.at::<35111>(crate::ix::U(((l) - 1) as usize))) == self.cur_lang)) {
                        {
                            new_trie_op = (*self.trie_op_val.at::<35111>(crate::ix::U(((l) - 1) as usize)));
                            break 'l_exit_f;
                        }
                    }
                    if (h > (trie_op_size).wrapping_neg()) {
                        h = (h).wrapping_sub(1i32);
                    } else {
                        h = trie_op_size;
                    }
                }
            }
        }
        new_trie_op
    }

    /// Let us suppose that a linked trie has already been constructed.
    /// Experience shows that we can often reduce its size by recognizing common
    /// subtries; therefore another hash table is introduced for this purpose,
    /// somewhat similar to `trie_op_hash`. The new hash table will be
    /// initialized to zero.
    /// The function `trie_node(p)` returns `p` if `p` is distinct from other nodes
    /// that it has seen, otherwise it returns the number of the first equivalent
    /// node that it has seen.
    /// Notice that we might make subtries equivalent even if they correspond to
    /// patterns for different languages, in which the trie ops might mean quite
    /// different things. That's perfectly all right.
    /// @<Declare procedures for preprocessing hyph...
    // §1126
    pub fn trie_node(&mut self, mut p: trie_pointer) -> trie_pointer {
        let mut trie_node: trie_pointer = 0;
        let mut h: trie_pointer = 0; // §1126
        let mut q: trie_pointer = 0; // §1126
        'l_exit_f: {
            h = (((((((((*self.trie_c.at::<1100001>(crate::ix::U((p) as usize)))).wrapping_add((1009i32).wrapping_mul((*self.trie_o.at::<1100001>(crate::ix::U((p) as usize)))))).wrapping_add((2718i32).wrapping_mul((*self.trie_l.at::<1100001>(crate::ix::U((p) as usize)))))).wrapping_add((3142i32).wrapping_mul((*self.trie_r.at::<1100001>(crate::ix::U((p) as usize)))))) as i64).abs()) % ((trie_size) as i64)) as i32);
            while true {
                {
                    q = (*self.trie_hash.at::<1100001>(crate::ix::U((h) as usize)));
                    if (q == 0i32) {
                        {
                            self.trie_hash[crate::ix::U((h) as usize)] = p;
                            trie_node = p;
                            break 'l_exit_f;
                        }
                    }
                    if (((((*self.trie_c.at::<1100001>(crate::ix::U((q) as usize))) == (*self.trie_c.at::<1100001>(crate::ix::U((p) as usize)))) && ((*self.trie_o.at::<1100001>(crate::ix::U((q) as usize))) == (*self.trie_o.at::<1100001>(crate::ix::U((p) as usize))))) && ((*self.trie_l.at::<1100001>(crate::ix::U((q) as usize))) == (*self.trie_l.at::<1100001>(crate::ix::U((p) as usize))))) && ((*self.trie_r.at::<1100001>(crate::ix::U((q) as usize))) == (*self.trie_r.at::<1100001>(crate::ix::U((p) as usize))))) {
                        {
                            trie_node = q;
                            break 'l_exit_f;
                        }
                    }
                    if (h > 0i32) {
                        h = (h).wrapping_sub(1i32);
                    } else {
                        h = trie_size;
                    }
                }
            }
        }
        trie_node
    }

    /// A neat recursive procedure is now able to compress a trie by
    /// traversing it and applying `trie_node` to its nodes in ``bottom up''
    /// fashion. We will compress the entire trie by clearing `trie_hash` to
    /// zero and then saying ``trie_root:=compress_trie(trie_root)`'.
    /// @<Declare procedures for preprocessing hyph...
    // §1127
    pub fn compress_trie(&mut self, mut p: trie_pointer) -> trie_pointer {
        let mut compress_trie: trie_pointer = 0;
        if (p == 0i32) {
            compress_trie = 0i32;
        } else {
            {
                { let __v1413 = self.compress_trie((*self.trie_l.at::<1100001>(crate::ix::U((p) as usize)))); self.trie_l[crate::ix::U((p) as usize)] = __v1413; }
                { let __v1414 = self.compress_trie((*self.trie_r.at::<1100001>(crate::ix::U((p) as usize)))); self.trie_r[crate::ix::U((p) as usize)] = __v1414; }
                compress_trie = self.trie_node(p);
            }
        }
        compress_trie
    }

    /// The `first_fit` procedure finds the smallest hole `z` in `trie` such that
    /// a trie family starting at a given node `p` will fit into vacant positions
    /// starting at `z`. If `c=trie_c[p]`, this means that location `z-c` must
    /// not already be taken by some other family, and that `z-c+@t$c^\prime$@>`
    /// must be vacant for all characters $c^\prime$ in the family. The procedure
    /// sets `trie_ref[p]` to `z-c` when the first fit has been found.
    /// @<Declare procedures for preprocessing hyph...
    // §1131
    pub fn first_fit(&mut self, mut p: trie_pointer) {
        let mut h: trie_pointer = 0; // §1131
        let mut z: trie_pointer = 0; // §1131
        let mut q: trie_pointer = 0; // §1131
        let mut c: ASCII_code = 0; // §1131
        let mut l: trie_pointer = 0; // §1131
        let mut r: trie_pointer = 0; // §1131
        let mut ll: i32 = 0; // §1131
        'l_found_f: {
            c = (*self.trie_c.at::<1100001>(crate::ix::U((p) as usize)));
            z = (*self.trie_min.at::<256>(crate::ix::U((c) as usize)));
            while true {
                {
                    'l_not_found_f: {
                        h = (z).wrapping_sub(c);
                        // §1132
                        if (self.trie_max < (h).wrapping_add(256i32)) {
                            {
                                if (trie_size <= (h).wrapping_add(256i32)) {
                                    self.overflow(1378i32, trie_size);
                                }
                                loop {
                                    self.trie_max = (self.trie_max).wrapping_add(1i32);
                                    { let __ix1415 = self.trie_max; let __v1416 = false; self.trie_taken[crate::ix::U(((__ix1415) - 1) as usize)] = __v1416; }
                                    { let __ix1417 = self.trie_max; let __v1418 = (self.trie_max).wrapping_add(1i32); self.trie[crate::ix::U((__ix1417) as usize)].set_rh(__v1418); }
                                    { let __ix1419 = self.trie_max; let __v1420 = (self.trie_max).wrapping_sub(1i32); self.trie[crate::ix::U((__ix1419) as usize)].set_lh(__v1420); }
                                    if (self.trie_max == (h).wrapping_add(256i32)) { break; }
                                }
                            }
                        }
                        // §1131
                        if (*self.trie_taken.at::<1100000>(crate::ix::U(((h) - 1) as usize))) {
                            break 'l_not_found_f;
                        }
                        // §1133
                        q = (*self.trie_r.at::<1100001>(crate::ix::U((p) as usize)));
                        while (q > 0i32) {
                            {
                                if ((*self.trie.at::<1100001>(crate::ix::U(((h).wrapping_add((*self.trie_c.at::<1100001>(crate::ix::U((q) as usize))))) as usize))).rh() == 0i32) {
                                    break 'l_not_found_f;
                                }
                                q = (*self.trie_r.at::<1100001>(crate::ix::U((q) as usize)));
                            }
                        }
                        break 'l_found_f;
                    }
                    // §1131
                    z = (*self.trie.at::<1100001>(crate::ix::U((z) as usize))).rh();
                }
            }
        }
        { let __v1421 = true; self.trie_taken[crate::ix::U(((h) - 1) as usize)] = __v1421; }
        // §1134
        self.trie_hash[crate::ix::U((p) as usize)] = h;
        q = p;
        loop {
            z = (h).wrapping_add((*self.trie_c.at::<1100001>(crate::ix::U((q) as usize))));
            l = (*self.trie.at::<1100001>(crate::ix::U((z) as usize))).lh();
            r = (*self.trie.at::<1100001>(crate::ix::U((z) as usize))).rh();
            self.trie[crate::ix::U((r) as usize)].set_lh(l);
            self.trie[crate::ix::U((l) as usize)].set_rh(r);
            self.trie[crate::ix::U((z) as usize)].set_rh(0i32);
            if (l < 256i32) {
                {
                    if (z < 256i32) {
                        ll = z;
                    } else {
                        ll = 256i32;
                    }
                    loop {
                        self.trie_min[crate::ix::U((l) as usize)] = r;
                        l = (l).wrapping_add(1i32);
                        if (l == ll) { break; }
                    }
                }
            }
            q = (*self.trie_r.at::<1100001>(crate::ix::U((q) as usize)));
            if (q == 0i32) { break; }
        }
    }

    /// To pack the entire linked trie, we use the following recursive procedure.
    /// @<Declare procedures for preprocessing hyph...
    // §1135
    pub fn trie_pack(&mut self, mut p: trie_pointer) {
        let mut q: trie_pointer = 0; // §1135
        loop {
            q = (*self.trie_l.at::<1100001>(crate::ix::U((p) as usize)));
            if ((q > 0i32) && ((*self.trie_hash.at::<1100001>(crate::ix::U((q) as usize))) == 0i32)) {
                {
                    self.first_fit(q);
                    self.trie_pack(q);
                }
            }
            p = (*self.trie_r.at::<1100001>(crate::ix::U((p) as usize)));
            if (p == 0i32) { break; }
        }
    }

    /// The fixing-up procedure is, of course, recursive. Since the linked trie
    /// usually has overlapping subtries, the same data may be moved several
    /// times; but that causes no harm, and at most as much work is done as it
    /// took to build the uncompressed trie.
    /// @<Declare procedures for preprocessing hyph...
    // §1137
    pub fn trie_fix(&mut self, mut p: trie_pointer) {
        let mut q: trie_pointer = 0; // §1137
        let mut c: ASCII_code = 0; // §1137
        let mut z: trie_pointer = 0; // §1137
        z = (*self.trie_hash.at::<1100001>(crate::ix::U((p) as usize)));
        loop {
            q = (*self.trie_l.at::<1100001>(crate::ix::U((p) as usize)));
            c = (*self.trie_c.at::<1100001>(crate::ix::U((p) as usize)));
            { let __v1422 = (*self.trie_hash.at::<1100001>(crate::ix::U((q) as usize))); self.trie[crate::ix::U(((z).wrapping_add(c)) as usize)].set_rh(__v1422); }
            self.trie[crate::ix::U(((z).wrapping_add(c)) as usize)].set_b1(c);
            { let __v1423 = (*self.trie_o.at::<1100001>(crate::ix::U((p) as usize))); self.trie[crate::ix::U(((z).wrapping_add(c)) as usize)].set_b0(__v1423); }
            if (q > 0i32) {
                self.trie_fix(q);
            }
            p = (*self.trie_r.at::<1100001>(crate::ix::U((p) as usize)));
            if (p == 0i32) { break; }
        }
    }

    /// Now let's go back to the easier problem, of building the linked
    /// trie.  When \.{INITEX} has scanned the `\.{\\patterns}' control
    /// sequence, it calls on `new_patterns` to do the right thing.
    /// @<Declare procedures for preprocessing hyph...
    // §1138
    pub fn new_patterns(&mut self) {
        let mut k: i32 = 0; // §1138
        let mut l: i32 = 0; // §1138
        let mut digit_sensed: bool = false; // §1138
        let mut v: quarterword = 0; // §1138
        let mut p: trie_pointer = 0; // §1138
        let mut q: trie_pointer = 0; // §1138
        let mut first_child: bool = false; // §1138
        let mut c: ASCII_code = 0; // §1138
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if self.trie_not_ready {
            {
                'l_done_f: {
                    if (__av_eqtb[crate::ix::U(((29327i32) - 1) as usize)].int() <= 0i32) {
                        self.cur_lang = 0i32;
                    } else {
                        if (__av_eqtb[crate::ix::U(((29327i32) - 1) as usize)].int() > 255i32) {
                            self.cur_lang = 0i32;
                        } else {
                            self.cur_lang = __av_eqtb[crate::ix::U(((29327i32) - 1) as usize)].int();
                        }
                    }
                    self.scan_left_brace();
                    // §1139
                    k = 0i32;
                    self.hyf[crate::ix::U((0i32) as usize)] = 0i32;
                    digit_sensed = false;
                    while true {
                        {
                            self.get_x_token();
                            match self.cur_cmd {
                                letter | other_char => {
                                    // §1140
                                    if ((digit_sensed || (self.cur_chr < 48i32)) || (self.cur_chr > 57i32)) {
                                        {
                                            if (self.cur_chr == 46i32) {
                                                self.cur_chr = 0i32;
                                            } else {
                                                {
                                                    self.cur_chr = __av_eqtb[crate::ix::U((((lc_code_base).wrapping_add(self.cur_chr)) - 1) as usize)].hh_rh();
                                                    if (self.cur_chr == 0i32) {
                                                        {
                                                            {
                                                                self.dg_mark();
                                                                if (self.interaction == error_stop_mode) {
                                                                }
                                                                if self.file_line_error_style_p {
                                                                    self.print_file_line();
                                                                } else {
                                                                    self.print_nl(264i32);
                                                                }
                                                                self.print(1384i32);
                                                            }
                                                            {
                                                                self.help_ptr = 1i32;
                                                                self.help_line[crate::ix::U((0i32) as usize)] = 1383i32;
                                                            }
                                                            self.error();
                                                        }
                                                    }
                                                }
                                            }
                                            if (k < 63i32) {
                                                {
                                                    k = (k).wrapping_add(1i32);
                                                    { let __v1424 = self.cur_chr; self.hc[crate::ix::U((k) as usize)] = __v1424; }
                                                    self.hyf[crate::ix::U((k) as usize)] = 0i32;
                                                    digit_sensed = false;
                                                }
                                            }
                                        }
                                    } else {
                                        if (k < 63i32) {
                                            {
                                                { let __v1425 = (self.cur_chr).wrapping_sub(48i32); self.hyf[crate::ix::U((k) as usize)] = __v1425; }
                                                digit_sensed = true;
                                            }
                                        }
                                    }
                                }
                                spacer | right_brace => {
                                    // §1139
                                    {
                                        if (k > 0i32) {
                                            // §1141
                                            {
                                                'l_done1_f: {
                                                    // §1143
                                                    if ((*self.hc.at::<66>(crate::ix::U((1i32) as usize))) == 0i32) {
                                                        self.hyf[crate::ix::U((0i32) as usize)] = 0i32;
                                                    }
                                                    if ((*self.hc.at::<66>(crate::ix::U((k) as usize))) == 0i32) {
                                                        self.hyf[crate::ix::U((k) as usize)] = 0i32;
                                                    }
                                                    l = k;
                                                    v = min_quarterword;
                                                    while true {
                                                        {
                                                            if ((*self.hyf.at::<65>(crate::ix::U((l) as usize))) != 0i32) {
                                                                v = self.new_trie_op((k).wrapping_sub(l), (*self.hyf.at::<65>(crate::ix::U((l) as usize))), v);
                                                            }
                                                            if (l > 0i32) {
                                                                l = (l).wrapping_sub(1i32);
                                                            } else {
                                                                break 'l_done1_f;
                                                            }
                                                        }
                                                    }
                                                }
                                                // §1141
                                                q = 0i32;
                                                { let __v1426 = self.cur_lang; self.hc[crate::ix::U((0i32) as usize)] = __v1426; }
                                                while (l <= k) {
                                                    {
                                                        c = (*self.hc.at::<66>(crate::ix::U((l) as usize)));
                                                        l = (l).wrapping_add(1i32);
                                                        p = (*self.trie_l.at::<1100001>(crate::ix::U((q) as usize)));
                                                        first_child = true;
                                                        while ((p > 0i32) && (c > (*self.trie_c.at::<1100001>(crate::ix::U((p) as usize))))) {
                                                            {
                                                                q = p;
                                                                p = (*self.trie_r.at::<1100001>(crate::ix::U((q) as usize)));
                                                                first_child = false;
                                                            }
                                                        }
                                                        if ((p == 0i32) || (c < (*self.trie_c.at::<1100001>(crate::ix::U((p) as usize))))) {
                                                            // §1142
                                                            {
                                                                if (self.trie_ptr == trie_size) {
                                                                    self.overflow(1378i32, trie_size);
                                                                }
                                                                self.trie_ptr = (self.trie_ptr).wrapping_add(1i32);
                                                                self.trie_r[crate::ix::U((self.trie_ptr) as usize)] = p;
                                                                p = self.trie_ptr;
                                                                self.trie_l[crate::ix::U((p) as usize)] = 0i32;
                                                                if first_child {
                                                                    self.trie_l[crate::ix::U((q) as usize)] = p;
                                                                } else {
                                                                    self.trie_r[crate::ix::U((q) as usize)] = p;
                                                                }
                                                                self.trie_c[crate::ix::U((p) as usize)] = c;
                                                                self.trie_o[crate::ix::U((p) as usize)] = min_quarterword;
                                                            }
                                                        }
                                                        // §1141
                                                        q = p;
                                                    }
                                                }
                                                if ((*self.trie_o.at::<1100001>(crate::ix::U((q) as usize))) != min_quarterword) {
                                                    {
                                                        {
                                                            self.dg_mark();
                                                            if (self.interaction == error_stop_mode) {
                                                            }
                                                            if self.file_line_error_style_p {
                                                                self.print_file_line();
                                                            } else {
                                                                self.print_nl(264i32);
                                                            }
                                                            self.print(1385i32);
                                                        }
                                                        {
                                                            self.help_ptr = 1i32;
                                                            self.help_line[crate::ix::U((0i32) as usize)] = 1383i32;
                                                        }
                                                        self.error();
                                                    }
                                                }
                                                self.trie_o[crate::ix::U((q) as usize)] = v;
                                            }
                                        }
                                        // §1139
                                        if (self.cur_cmd == right_brace) {
                                            break 'l_done_f;
                                        }
                                        k = 0i32;
                                        self.hyf[crate::ix::U((0i32) as usize)] = 0i32;
                                        digit_sensed = false;
                                    }
                                }
                                _ => {
                                    {
                                        {
                                            self.dg_mark();
                                            if (self.interaction == error_stop_mode) {
                                            }
                                            if self.file_line_error_style_p {
                                                self.print_file_line();
                                            } else {
                                                self.print_nl(264i32);
                                            }
                                            self.print(1382i32);
                                        }
                                        self.print_esc(1380i32);
                                        {
                                            self.help_ptr = 1i32;
                                            self.help_line[crate::ix::U((0i32) as usize)] = 1383i32;
                                        }
                                        self.error();
                                    }
                                }
                            }
                        }
                    }
                }
                // §1138
                if (__av_eqtb[crate::ix::U(((29387i32) - 1) as usize)].int() > 0i32) {
                    // §1856
                    {
                        c = self.cur_lang;
                        first_child = false;
                        p = 0i32;
                        loop {
                            q = p;
                            p = (*self.trie_r.at::<1100001>(crate::ix::U((q) as usize)));
                            if ((p == 0i32) || (c <= (*self.trie_c.at::<1100001>(crate::ix::U((p) as usize))))) { break; }
                        }
                        if ((p == 0i32) || (c < (*self.trie_c.at::<1100001>(crate::ix::U((p) as usize))))) {
                            // §1142
                            {
                                if (self.trie_ptr == trie_size) {
                                    self.overflow(1378i32, trie_size);
                                }
                                self.trie_ptr = (self.trie_ptr).wrapping_add(1i32);
                                self.trie_r[crate::ix::U((self.trie_ptr) as usize)] = p;
                                p = self.trie_ptr;
                                self.trie_l[crate::ix::U((p) as usize)] = 0i32;
                                if first_child {
                                    self.trie_l[crate::ix::U((q) as usize)] = p;
                                } else {
                                    self.trie_r[crate::ix::U((q) as usize)] = p;
                                }
                                self.trie_c[crate::ix::U((p) as usize)] = c;
                                self.trie_o[crate::ix::U((p) as usize)] = min_quarterword;
                            }
                        }
                        // §1856
                        q = p;
                        // §1857
                        p = (*self.trie_l.at::<1100001>(crate::ix::U((q) as usize)));
                        first_child = true;
                        {
                            let __for_end_6 = 255i32;
                            c = 0i32;
                            while c <= __for_end_6 {
                                if ((__av_eqtb[crate::ix::U((((lc_code_base).wrapping_add(c)) - 1) as usize)].hh_rh() > 0i32) || ((c == 255i32) && first_child)) {
                                    {
                                        if (p == 0i32) {
                                            // §1142
                                            {
                                                if (self.trie_ptr == trie_size) {
                                                    self.overflow(1378i32, trie_size);
                                                }
                                                self.trie_ptr = (self.trie_ptr).wrapping_add(1i32);
                                                self.trie_r[crate::ix::U((self.trie_ptr) as usize)] = p;
                                                p = self.trie_ptr;
                                                self.trie_l[crate::ix::U((p) as usize)] = 0i32;
                                                if first_child {
                                                    self.trie_l[crate::ix::U((q) as usize)] = p;
                                                } else {
                                                    self.trie_r[crate::ix::U((q) as usize)] = p;
                                                }
                                                self.trie_c[crate::ix::U((p) as usize)] = c;
                                                self.trie_o[crate::ix::U((p) as usize)] = min_quarterword;
                                            }
                                        } else {
                                            // §1857
                                            self.trie_c[crate::ix::U((p) as usize)] = c;
                                        }
                                        { let __v1427 = __av_eqtb[crate::ix::U((((lc_code_base).wrapping_add(c)) - 1) as usize)].hh_rh(); self.trie_o[crate::ix::U((p) as usize)] = __v1427; }
                                        q = p;
                                        p = (*self.trie_r.at::<1100001>(crate::ix::U((q) as usize)));
                                        first_child = false;
                                    }
                                }
                                c = c.wrapping_add(1);
                            }
                        }
                        if first_child {
                            self.trie_l[crate::ix::U((q) as usize)] = 0i32;
                        } else {
                            self.trie_r[crate::ix::U((q) as usize)] = 0i32;
                        }
                    }
                }
            }
        } else {
            // §1138
            {
                {
                    self.dg_mark();
                    if (self.interaction == error_stop_mode) {
                    }
                    if self.file_line_error_style_p {
                        self.print_file_line();
                    } else {
                        self.print_nl(264i32);
                    }
                    self.print(1379i32);
                }
                self.print_esc(1380i32);
                {
                    self.help_ptr = 1i32;
                    self.help_line[crate::ix::U((0i32) as usize)] = 1381i32;
                }
                self.error();
                { let __v1428 = self.scan_toks(false, false); __av_mem[crate::ix::U((garbage) as usize)].set_hh_rh(__v1428); }
                self.flush_list(self.def_ref);
            }
        }
    }

    /// Finally we put everything together: Here is how the trie gets to its
    /// final, efficient form.
    /// The following packing routine is rigged so that the root of the linked
    /// tree gets mapped into location 1 of `trie`, as required by the hyphenation
    /// algorithm. This happens because the first call of `first_fit` will
    /// ``take'' location~1.
    /// @<Declare procedures for preprocessing hyphenation patterns
    // §1144
    pub fn init_trie(&mut self) {
        let mut p: trie_pointer = 0; // §1144
        let mut j: i32 = 0; // §1144
        let mut k: i32 = 0; // §1144
        let mut t: i32 = 0; // §1144
        let mut r: trie_pointer = 0; // §1144
        let mut s: trie_pointer = 0; // §1144
        let mut h: two_halves = two_halves::default(); // §1144
        // §1123
        self.op_start[crate::ix::U((0i32) as usize)] = (0i32).wrapping_neg();
        {
            let __for_end_2 = 255i32;
            j = 1i32;
            while j <= __for_end_2 {
                { let __v1429 = ((*self.op_start.at::<256>(crate::ix::U(((j).wrapping_sub(1i32)) as usize)))).wrapping_add((*self.trie_used.at::<256>(crate::ix::U(((j).wrapping_sub(1i32)) as usize)))); self.op_start[crate::ix::U((j) as usize)] = __v1429; }
                j = j.wrapping_add(1);
            }
        }
        {
            let __for_end_2 = self.trie_op_ptr;
            j = 1i32;
            while j <= __for_end_2 {
                { let __v1430 = ((*self.op_start.at::<256>(crate::ix::U(((*self.trie_op_lang.at::<35111>(crate::ix::U(((j) - 1) as usize)))) as usize)))).wrapping_add((*self.trie_op_val.at::<35111>(crate::ix::U(((j) - 1) as usize)))); self.trie_op_hash[crate::ix::U(((j) + 35111) as usize)] = __v1430; }
                j = j.wrapping_add(1);
            }
        }
        {
            let __for_end_2 = self.trie_op_ptr;
            j = 1i32;
            while j <= __for_end_2 {
                while ((*self.trie_op_hash.at::<70223>(crate::ix::U(((j) + 35111) as usize))) > j) {
                    {
                        k = (*self.trie_op_hash.at::<70223>(crate::ix::U(((j) + 35111) as usize)));
                        t = (*self.hyf_distance.at::<35111>(crate::ix::U(((k) - 1) as usize)));
                        { let __v1431 = (*self.hyf_distance.at::<35111>(crate::ix::U(((j) - 1) as usize))); self.hyf_distance[crate::ix::U(((k) - 1) as usize)] = __v1431; }
                        self.hyf_distance[crate::ix::U(((j) - 1) as usize)] = t;
                        t = (*self.hyf_num.at::<35111>(crate::ix::U(((k) - 1) as usize)));
                        { let __v1432 = (*self.hyf_num.at::<35111>(crate::ix::U(((j) - 1) as usize))); self.hyf_num[crate::ix::U(((k) - 1) as usize)] = __v1432; }
                        self.hyf_num[crate::ix::U(((j) - 1) as usize)] = t;
                        t = (*self.hyf_next.at::<35111>(crate::ix::U(((k) - 1) as usize)));
                        { let __v1433 = (*self.hyf_next.at::<35111>(crate::ix::U(((j) - 1) as usize))); self.hyf_next[crate::ix::U(((k) - 1) as usize)] = __v1433; }
                        self.hyf_next[crate::ix::U(((j) - 1) as usize)] = t;
                        { let __v1434 = (*self.trie_op_hash.at::<70223>(crate::ix::U(((k) + 35111) as usize))); self.trie_op_hash[crate::ix::U(((j) + 35111) as usize)] = __v1434; }
                        self.trie_op_hash[crate::ix::U(((k) + 35111) as usize)] = k;
                    }
                }
                j = j.wrapping_add(1);
            }
        }
        // §1130
        {
            let __for_end_2 = trie_size;
            p = 0i32;
            while p <= __for_end_2 {
                self.trie_hash[crate::ix::U((p) as usize)] = 0i32;
                p = p.wrapping_add(1);
            }
        }
        { let __v1435 = self.compress_trie((*self.trie_r.at::<1100001>(crate::ix::U((0i32) as usize)))); self.trie_r[crate::ix::U((0i32) as usize)] = __v1435; }
        { let __v1436 = self.compress_trie((*self.trie_l.at::<1100001>(crate::ix::U((0i32) as usize)))); self.trie_l[crate::ix::U((0i32) as usize)] = __v1436; }
        {
            let __for_end_2 = self.trie_ptr;
            p = 0i32;
            while p <= __for_end_2 {
                self.trie_hash[crate::ix::U((p) as usize)] = 0i32;
                p = p.wrapping_add(1);
            }
        }
        {
            let __for_end_2 = 255i32;
            p = 0i32;
            while p <= __for_end_2 {
                self.trie_min[crate::ix::U((p) as usize)] = (p).wrapping_add(1i32);
                p = p.wrapping_add(1);
            }
        }
        self.trie[crate::ix::U((0i32) as usize)].set_rh(1i32);
        self.trie_max = 0i32;
        // §1144
        if ((*self.trie_l.at::<1100001>(crate::ix::U((0i32) as usize))) != 0i32) {
            {
                self.first_fit((*self.trie_l.at::<1100001>(crate::ix::U((0i32) as usize))));
                self.trie_pack((*self.trie_l.at::<1100001>(crate::ix::U((0i32) as usize))));
            }
        }
        if ((*self.trie_r.at::<1100001>(crate::ix::U((0i32) as usize))) != 0i32) {
            // §1858
            {
                if ((*self.trie_l.at::<1100001>(crate::ix::U((0i32) as usize))) == 0i32) {
                    {
                        let __for_end_5 = 255i32;
                        p = 0i32;
                        while p <= __for_end_5 {
                            self.trie_min[crate::ix::U((p) as usize)] = (p).wrapping_add(2i32);
                            p = p.wrapping_add(1);
                        }
                    }
                }
                self.first_fit((*self.trie_r.at::<1100001>(crate::ix::U((0i32) as usize))));
                self.trie_pack((*self.trie_r.at::<1100001>(crate::ix::U((0i32) as usize))));
                self.hyph_start = (*self.trie_hash.at::<1100001>(crate::ix::U(((*self.trie_r.at::<1100001>(crate::ix::U((0i32) as usize)))) as usize)));
            }
        }
        // §1136
        h.set_rh(0i32);
        h.set_b0(min_quarterword);
        h.set_b1(min_quarterword);
        if (self.trie_max == 0i32) {
            {
                {
                    let __for_end_4 = 256i32;
                    r = 0i32;
                    while r <= __for_end_4 {
                        self.trie[crate::ix::U((r) as usize)] = h;
                        r = r.wrapping_add(1);
                    }
                }
                self.trie_max = 256i32;
            }
        } else {
            {
                if ((*self.trie_r.at::<1100001>(crate::ix::U((0i32) as usize))) > 0i32) {
                    self.trie_fix((*self.trie_r.at::<1100001>(crate::ix::U((0i32) as usize))));
                }
                if ((*self.trie_l.at::<1100001>(crate::ix::U((0i32) as usize))) > 0i32) {
                    self.trie_fix((*self.trie_l.at::<1100001>(crate::ix::U((0i32) as usize))));
                }
                r = 0i32;
                loop {
                    s = (*self.trie.at::<1100001>(crate::ix::U((r) as usize))).rh();
                    self.trie[crate::ix::U((r) as usize)] = h;
                    r = s;
                    if (r > self.trie_max) { break; }
                }
            }
        }
        self.trie[crate::ix::U((0i32) as usize)].set_b1(63i32);
        // §1144
        self.trie_not_ready = false;
    }

    /// Since `line_break` is a rather lengthy procedure---sort of a small world unto
    /// itself---we must build it up little by little, somewhat more cautiously
    /// than we have done with the simpler procedures of \TeX. Here is the
    /// general outline.
    // §992
    pub fn line_break(&mut self, mut d: bool) {
        let mut q: halfword = 0; // §1039
        let mut r: halfword = 0; // §1039
        let mut s: halfword = 0; // §1039
        let mut prev_s: halfword = 0; // §1039
        let mut f: internal_font_number = 0; // §1039
        let mut j: small_number = 0; // §1071
        let mut c: i32 = 0; // §1071
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_done_f: {
            self.pack_begin_line = self.cur_list.ml_field;
            self.ls_pack_tag = (*self.ls_nest_tag.at::<1001>(crate::ix::U((self.nest_ptr) as usize)));
            // §993
            { let __v1437 = __av_mem[crate::ix::U((self.cur_list.head_field) as usize)].hh_rh(); __av_mem[crate::ix::U((temp_head) as usize)].set_hh_rh(__v1437); }
            if (self.cur_list.tail_field >= self.hi_mem_min) {
                {
                    self.prev_tail = self.cur_list.tail_field;
                    { let __ix1438 = self.cur_list.tail_field; let __v1439 = self.new_penalty(inf_penalty); __av_mem[crate::ix::U((__ix1438) as usize)].set_hh_rh(__v1439); }
                    self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                }
            } else {
                if (__av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_b0() != glue_node) {
                    {
                        self.prev_tail = self.cur_list.tail_field;
                        { let __ix1440 = self.cur_list.tail_field; let __v1441 = self.new_penalty(inf_penalty); __av_mem[crate::ix::U((__ix1440) as usize)].set_hh_rh(__v1441); }
                        self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                    }
                } else {
                    {
                        { let __ix1442 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1442) as usize)].set_hh_b0(penalty_node); }
                        self.delete_glue_ref(__av_mem[crate::ix::U(((self.cur_list.tail_field).wrapping_add(1i32)) as usize)].hh_lh());
                        self.flush_node_list(__av_mem[crate::ix::U(((self.cur_list.tail_field).wrapping_add(1i32)) as usize)].hh_rh());
                        { let __ix1443 = (self.cur_list.tail_field).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1443) as usize)].set_int(inf_penalty); }
                    }
                }
            }
            { let __ix1444 = self.cur_list.tail_field; let __v1445 = self.new_param_glue(par_fill_skip_code); __av_mem[crate::ix::U((__ix1444) as usize)].set_hh_rh(__v1445); }
            self.last_line_fill = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
            self.init_cur_lang = (self.cur_list.pg_field % 65536i32);
            self.init_l_hyf = (self.cur_list.pg_field / 4194304i32);
            self.init_r_hyf = ((self.cur_list.pg_field / 65536i32) % 64i32);
            self.pop_nest();
            // §1004
            self.no_shrink_error_yet = true;
            if ((__av_mem[crate::ix::U((__av_eqtb[crate::ix::U(((26635i32) - 1) as usize)].hh_rh()) as usize)].hh_b1() != normal) && (__av_mem[crate::ix::U(((__av_eqtb[crate::ix::U(((26635i32) - 1) as usize)].hh_rh()).wrapping_add(3i32)) as usize)].int() != 0i32)) {
                {
                    { let __v1446 = self.finite_shrink(__av_eqtb[crate::ix::U(((26635i32) - 1) as usize)].hh_rh()); __av_eqtb[crate::ix::U(((26635i32) - 1) as usize)].set_hh_rh(__v1446); }
                }
            }
            if ((__av_mem[crate::ix::U((__av_eqtb[crate::ix::U(((26636i32) - 1) as usize)].hh_rh()) as usize)].hh_b1() != normal) && (__av_mem[crate::ix::U(((__av_eqtb[crate::ix::U(((26636i32) - 1) as usize)].hh_rh()).wrapping_add(3i32)) as usize)].int() != 0i32)) {
                {
                    { let __v1447 = self.finite_shrink(__av_eqtb[crate::ix::U(((26636i32) - 1) as usize)].hh_rh()); __av_eqtb[crate::ix::U(((26636i32) - 1) as usize)].set_hh_rh(__v1447); }
                }
            }
            q = __av_eqtb[crate::ix::U(((26635i32) - 1) as usize)].hh_rh();
            r = __av_eqtb[crate::ix::U(((26636i32) - 1) as usize)].hh_rh();
            { let __v1448 = (__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int()).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].int()); self.background[crate::ix::U(((1i32) - 1) as usize)] = __v1448; }
            self.background[crate::ix::U(((2i32) - 1) as usize)] = 0i32;
            self.background[crate::ix::U(((3i32) - 1) as usize)] = 0i32;
            self.background[crate::ix::U(((4i32) - 1) as usize)] = 0i32;
            self.background[crate::ix::U(((5i32) - 1) as usize)] = 0i32;
            { let __ix1449 = (2i32).wrapping_add(__av_mem[crate::ix::U((q) as usize)].hh_b0()); let __v1450 = __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].int(); self.background[crate::ix::U(((__ix1449) - 1) as usize)] = __v1450; }
            { let __ix1451 = (2i32).wrapping_add(__av_mem[crate::ix::U((r) as usize)].hh_b0()); let __v1452 = ((*self.background.at::<8>(crate::ix::U((((2i32).wrapping_add(__av_mem[crate::ix::U((r) as usize)].hh_b0())) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].int()); self.background[crate::ix::U(((__ix1451) - 1) as usize)] = __v1452; }
            { let __v1453 = (__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int()).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int()); self.background[crate::ix::U(((6i32) - 1) as usize)] = __v1453; }
            if (__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) {
                {
                    self.background[crate::ix::U(((7i32) - 1) as usize)] = 0i32;
                    self.background[crate::ix::U(((8i32) - 1) as usize)] = 0i32;
                    self.max_stretch_ratio = (1i32).wrapping_neg();
                    self.max_shrink_ratio = (1i32).wrapping_neg();
                    self.cur_font_step = (1i32).wrapping_neg();
                    self.prev_char_p = null;
                }
            }
            // §1844
            self.do_last_line_fit = false;
            self.active_node_size = active_node_size_normal;
            if (__av_eqtb[crate::ix::U(((29385i32) - 1) as usize)].int() > 0i32) {
                {
                    q = __av_mem[crate::ix::U(((self.last_line_fill).wrapping_add(1i32)) as usize)].hh_lh();
                    if ((__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].int() > 0i32) && (__av_mem[crate::ix::U((q) as usize)].hh_b0() > normal)) {
                        if ((((*self.background.at::<8>(crate::ix::U(((3i32) - 1) as usize))) == 0i32) && ((*self.background.at::<8>(crate::ix::U(((4i32) - 1) as usize))) == 0i32)) && ((*self.background.at::<8>(crate::ix::U(((5i32) - 1) as usize))) == 0i32)) {
                            {
                                self.do_last_line_fit = true;
                                self.active_node_size = active_node_size_extended;
                                self.fill_width[crate::ix::U((0i32) as usize)] = 0i32;
                                self.fill_width[crate::ix::U((1i32) as usize)] = 0i32;
                                self.fill_width[crate::ix::U((2i32) as usize)] = 0i32;
                                { let __ix1454 = (__av_mem[crate::ix::U((q) as usize)].hh_b0()).wrapping_sub(1i32); let __v1455 = __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].int(); self.fill_width[crate::ix::U((__ix1454) as usize)] = __v1455; }
                            }
                        }
                    }
                }
            }
            // §1011
            self.minimum_demerits = awful_bad;
            self.minimal_demerits[crate::ix::U((tight_fit) as usize)] = awful_bad;
            self.minimal_demerits[crate::ix::U((decent_fit) as usize)] = awful_bad;
            self.minimal_demerits[crate::ix::U((loose_fit) as usize)] = awful_bad;
            self.minimal_demerits[crate::ix::U((very_loose_fit) as usize)] = awful_bad;
            // §1025
            if (__av_eqtb[crate::ix::U(((par_shape_loc) - 1) as usize)].hh_rh() == null) {
                if (__av_eqtb[crate::ix::U(((29920i32) - 1) as usize)].int() == 0i32) {
                    {
                        self.last_special_line = 0i32;
                        self.second_width = __av_eqtb[crate::ix::U(((29906i32) - 1) as usize)].int();
                        self.second_indent = 0i32;
                    }
                } else {
                    // §1026
                    {
                        self.last_special_line = (__av_eqtb[crate::ix::U(((29318i32) - 1) as usize)].int()).wrapping_abs();
                        if (__av_eqtb[crate::ix::U(((29318i32) - 1) as usize)].int() < 0i32) {
                            {
                                self.first_width = (__av_eqtb[crate::ix::U(((29906i32) - 1) as usize)].int()).wrapping_sub((__av_eqtb[crate::ix::U(((29920i32) - 1) as usize)].int()).wrapping_abs());
                                if (__av_eqtb[crate::ix::U(((29920i32) - 1) as usize)].int() >= 0i32) {
                                    self.first_indent = __av_eqtb[crate::ix::U(((29920i32) - 1) as usize)].int();
                                } else {
                                    self.first_indent = 0i32;
                                }
                                self.second_width = __av_eqtb[crate::ix::U(((29906i32) - 1) as usize)].int();
                                self.second_indent = 0i32;
                            }
                        } else {
                            {
                                self.first_width = __av_eqtb[crate::ix::U(((29906i32) - 1) as usize)].int();
                                self.first_indent = 0i32;
                                self.second_width = (__av_eqtb[crate::ix::U(((29906i32) - 1) as usize)].int()).wrapping_sub((__av_eqtb[crate::ix::U(((29920i32) - 1) as usize)].int()).wrapping_abs());
                                if (__av_eqtb[crate::ix::U(((29920i32) - 1) as usize)].int() >= 0i32) {
                                    self.second_indent = __av_eqtb[crate::ix::U(((29920i32) - 1) as usize)].int();
                                } else {
                                    self.second_indent = 0i32;
                                }
                            }
                        }
                    }
                }
            } else {
                // §1025
                {
                    self.last_special_line = (__av_mem[crate::ix::U((__av_eqtb[crate::ix::U(((par_shape_loc) - 1) as usize)].hh_rh()) as usize)].hh_lh()).wrapping_sub(1i32);
                    self.second_width = __av_mem[crate::ix::U(((__av_eqtb[crate::ix::U(((par_shape_loc) - 1) as usize)].hh_rh()).wrapping_add((2i32).wrapping_mul((self.last_special_line).wrapping_add(1i32)))) as usize)].int();
                    self.second_indent = __av_mem[crate::ix::U((((__av_eqtb[crate::ix::U(((par_shape_loc) - 1) as usize)].hh_rh()).wrapping_add((2i32).wrapping_mul(self.last_special_line))).wrapping_add(1i32)) as usize)].int();
                }
            }
            if (__av_eqtb[crate::ix::U(((29296i32) - 1) as usize)].int() == 0i32) {
                self.easy_line = self.last_special_line;
            } else {
                self.easy_line = max_halfword;
            }
            // §1040
            self.threshold = __av_eqtb[crate::ix::U(((29277i32) - 1) as usize)].int();
            if (self.threshold >= 0i32) {
                {
                    if (__av_eqtb[crate::ix::U(((29309i32) - 1) as usize)].int() > 0i32) {
                        {
                            self.begin_diagnostic();
                            self.print_nl(1360i32);
                        }
                    }
                    self.second_pass = false;
                    self.final_pass = false;
                }
            } else {
                {
                    self.threshold = __av_eqtb[crate::ix::U(((29278i32) - 1) as usize)].int();
                    self.second_pass = true;
                    self.final_pass = (__av_eqtb[crate::ix::U(((29923i32) - 1) as usize)].int() <= 0i32);
                    if (__av_eqtb[crate::ix::U(((29309i32) - 1) as usize)].int() > 0i32) {
                        self.begin_diagnostic();
                    }
                }
            }
            while true {
                {
                    if (self.threshold > inf_bad) {
                        self.threshold = inf_bad;
                    }
                    if self.second_pass {
                        // §1069
                        {
                            if self.trie_not_ready {
                                self.init_trie();
                            }
                            self.cur_lang = self.init_cur_lang;
                            self.l_hyf = self.init_l_hyf;
                            self.r_hyf = self.init_r_hyf;
                            if ((*self.trie.at::<1100001>(crate::ix::U(((self.hyph_start).wrapping_add(self.cur_lang)) as usize))).b1() != self.cur_lang) {
                                self.hyph_index = 0i32;
                            } else {
                                self.hyph_index = (*self.trie.at::<1100001>(crate::ix::U(((self.hyph_start).wrapping_add(self.cur_lang)) as usize))).rh();
                            }
                        }
                    }
                    // §1041
                    q = self.get_node(self.active_node_size);
                    __av_mem[crate::ix::U((q) as usize)].set_hh_b0(unhyphenated);
                    __av_mem[crate::ix::U((q) as usize)].set_hh_b1(decent_fit);
                    __av_mem[crate::ix::U((q) as usize)].set_hh_rh(last_active);
                    __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_rh(null);
                    { let __v1456 = (self.cur_list.pg_field).wrapping_add(1i32); __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_lh(__v1456); }
                    __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].set_int(0i32);
                    __av_mem[crate::ix::U((active) as usize)].set_hh_rh(q);
                    if self.do_last_line_fit {
                        // §1846
                        {
                            __av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].set_int(0i32);
                            __av_mem[crate::ix::U(((q).wrapping_add(4i32)) as usize)].set_int(0i32);
                        }
                    }
                    // §1041
                    { let __v1457 = (*self.background.at::<8>(crate::ix::U(((1i32) - 1) as usize))); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1457; }
                    { let __v1458 = (*self.background.at::<8>(crate::ix::U(((2i32) - 1) as usize))); self.active_width[crate::ix::U(((2i32) - 1) as usize)] = __v1458; }
                    { let __v1459 = (*self.background.at::<8>(crate::ix::U(((3i32) - 1) as usize))); self.active_width[crate::ix::U(((3i32) - 1) as usize)] = __v1459; }
                    { let __v1460 = (*self.background.at::<8>(crate::ix::U(((4i32) - 1) as usize))); self.active_width[crate::ix::U(((4i32) - 1) as usize)] = __v1460; }
                    { let __v1461 = (*self.background.at::<8>(crate::ix::U(((5i32) - 1) as usize))); self.active_width[crate::ix::U(((5i32) - 1) as usize)] = __v1461; }
                    { let __v1462 = (*self.background.at::<8>(crate::ix::U(((6i32) - 1) as usize))); self.active_width[crate::ix::U(((6i32) - 1) as usize)] = __v1462; }
                    if (__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) {
                        {
                            { let __v1463 = (*self.background.at::<8>(crate::ix::U(((7i32) - 1) as usize))); self.active_width[crate::ix::U(((7i32) - 1) as usize)] = __v1463; }
                            { let __v1464 = (*self.background.at::<8>(crate::ix::U(((8i32) - 1) as usize))); self.active_width[crate::ix::U(((8i32) - 1) as usize)] = __v1464; }
                        }
                    }
                    self.passive = null;
                    self.printed_node = temp_head;
                    self.pass_number = 0i32;
                    self.font_in_short_display = null_font;
                    // §1040
                    self.cur_p = __av_mem[crate::ix::U((temp_head) as usize)].hh_rh();
                    self.auto_breaking = true;
                    self.prev_p = self.cur_p;
                    self.prev_char_p = null;
                    self.prev_legal = null;
                    self.rejected_cur_p = null;
                    self.try_prev_break = false;
                    self.before_rejected_cur_p = false;
                    self.first_p = self.cur_p;
                    while ((self.cur_p != null) && (__av_mem[crate::ix::U((active) as usize)].hh_rh() != last_active)) {
                        // §1043
                        {
                            'l_done5_f: {
                                if (self.cur_p >= self.hi_mem_min) {
                                    // §1044
                                    {
                                        self.prev_p = self.cur_p;
                                        loop {
                                            f = __av_mem[crate::ix::U((self.cur_p) as usize)].hh_b0();
                                            { let __v1465 = ((*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add({ let __s1467 = (((*self.width_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add({ let __s1466 = (((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(self.effective_char(true, f, __av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1()))) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1466))) }.qqqq_b0())) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1467))) }.int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1465; }
                                            if ((__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) && self.check_expand_pars(f)) {
                                                {
                                                    self.prev_char_p = self.cur_p;
                                                    { let __v1468 = ((*self.active_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_add(self.char_stretch(f, __av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1())); self.active_width[crate::ix::U(((7i32) - 1) as usize)] = __v1468; }
                                                    { let __v1469 = ((*self.active_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_add(self.char_shrink(f, __av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1())); self.active_width[crate::ix::U(((8i32) - 1) as usize)] = __v1469; }
                                                }
                                            }
                                            self.cur_p = __av_mem[crate::ix::U((self.cur_p) as usize)].hh_rh();
                                            if (!(self.cur_p >= self.hi_mem_min)) { break; }
                                        }
                                    }
                                }
                                // §1043
                                match __av_mem[crate::ix::U((self.cur_p) as usize)].hh_b0() {
                                    hlist_node | vlist_node | rule_node => {
                                        { let __v1470 = ((*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1470; }
                                    }
                                    whatsit_node => {
                                        // §1610
                                        {
                                            if (__av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1() == language_node) {
                                                {
                                                    self.cur_lang = __av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_rh();
                                                    self.l_hyf = __av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_b0();
                                                    self.r_hyf = __av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_b1();
                                                }
                                            }
                                            if ((__av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1() == pdf_refxform_node) || (__av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1() == pdf_refximage_node)) {
                                                { let __v1471 = ((*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1471; }
                                            }
                                        }
                                    }
                                    glue_node => {
                                        // §1043
                                        {
                                            // §1045
                                            if self.auto_breaking {
                                                {
                                                    if (self.prev_p >= self.hi_mem_min) {
                                                        self.try_break(0i32, unhyphenated);
                                                    } else {
                                                        if (__av_mem[crate::ix::U((self.prev_p) as usize)].hh_b0() < math_node) {
                                                            self.try_break(0i32, unhyphenated);
                                                        } else {
                                                            if ((__av_mem[crate::ix::U((self.prev_p) as usize)].hh_b0() == kern_node) && (__av_mem[crate::ix::U((self.prev_p) as usize)].hh_b1() != explicit)) {
                                                                self.try_break(0i32, unhyphenated);
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                            if ((__av_mem[crate::ix::U((__av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_lh()) as usize)].hh_b1() != normal) && (__av_mem[crate::ix::U(((__av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_lh()).wrapping_add(3i32)) as usize)].int() != 0i32)) {
                                                {
                                                    { let __ix1472 = (self.cur_p).wrapping_add(1i32); let __v1473 = self.finite_shrink(__av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_lh()); __av_mem[crate::ix::U((__ix1472) as usize)].set_hh_lh(__v1473); }
                                                }
                                            }
                                            q = __av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_lh();
                                            { let __v1474 = ((*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1474; }
                                            { let __ix1475 = (2i32).wrapping_add(__av_mem[crate::ix::U((q) as usize)].hh_b0()); let __v1476 = ((*self.active_width.at::<8>(crate::ix::U((((2i32).wrapping_add(__av_mem[crate::ix::U((q) as usize)].hh_b0())) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].int()); self.active_width[crate::ix::U(((__ix1475) - 1) as usize)] = __v1476; }
                                            { let __v1477 = ((*self.active_width.at::<8>(crate::ix::U(((6i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int()); self.active_width[crate::ix::U(((6i32) - 1) as usize)] = __v1477; }
                                            // §1043
                                            if (self.second_pass && self.auto_breaking) {
                                                // §1072
                                                {
                                                    'l_done1_f: {
                                                        prev_s = self.cur_p;
                                                        s = __av_mem[crate::ix::U((prev_s) as usize)].hh_rh();
                                                        if (s != null) {
                                                            {
                                                                'l_done4_f: {
                                                                    'l_done3_f: {
                                                                        'l_done2_f: {
                                                                            // §1074
                                                                            while true {
                                                                                {
                                                                                    'l_continue_f: {
                                                                                        if (s >= self.hi_mem_min) {
                                                                                            {
                                                                                                c = __av_mem[crate::ix::U((s) as usize)].hh_b1();
                                                                                                self.hf = __av_mem[crate::ix::U((s) as usize)].hh_b0();
                                                                                            }
                                                                                        } else {
                                                                                            if (__av_mem[crate::ix::U((s) as usize)].hh_b0() == ligature_node) {
                                                                                                if (__av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_rh() == null) {
                                                                                                    break 'l_continue_f;
                                                                                                } else {
                                                                                                    {
                                                                                                        q = __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_rh();
                                                                                                        c = __av_mem[crate::ix::U((q) as usize)].hh_b1();
                                                                                                        self.hf = __av_mem[crate::ix::U((q) as usize)].hh_b0();
                                                                                                    }
                                                                                                }
                                                                                            } else {
                                                                                                if ((__av_mem[crate::ix::U((s) as usize)].hh_b0() == kern_node) && (__av_mem[crate::ix::U((s) as usize)].hh_b1() == normal)) {
                                                                                                    break 'l_continue_f;
                                                                                                } else {
                                                                                                    if ((__av_mem[crate::ix::U((s) as usize)].hh_b0() == math_node) && (__av_mem[crate::ix::U((s) as usize)].hh_b1() >= L_code)) {
                                                                                                        break 'l_continue_f;
                                                                                                    } else {
                                                                                                        if (__av_mem[crate::ix::U((s) as usize)].hh_b0() == whatsit_node) {
                                                                                                            {
                                                                                                                // §1611
                                                                                                                if (__av_mem[crate::ix::U((s) as usize)].hh_b1() == language_node) {
                                                                                                                    {
                                                                                                                        self.cur_lang = __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_rh();
                                                                                                                        self.l_hyf = __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_b0();
                                                                                                                        self.r_hyf = __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_b1();
                                                                                                                        if ((*self.trie.at::<1100001>(crate::ix::U(((self.hyph_start).wrapping_add(self.cur_lang)) as usize))).b1() != self.cur_lang) {
                                                                                                                            self.hyph_index = 0i32;
                                                                                                                        } else {
                                                                                                                            self.hyph_index = (*self.trie.at::<1100001>(crate::ix::U(((self.hyph_start).wrapping_add(self.cur_lang)) as usize))).rh();
                                                                                                                        }
                                                                                                                    }
                                                                                                                }
                                                                                                                // §1074
                                                                                                                break 'l_continue_f;
                                                                                                            }
                                                                                                        } else {
                                                                                                            break 'l_done1_f;
                                                                                                        }
                                                                                                    }
                                                                                                }
                                                                                            }
                                                                                        }
                                                                                        if (self.hyph_index == 0i32) {
                                                                                            { let __v1478 = __av_eqtb[crate::ix::U((((lc_code_base).wrapping_add(c)) - 1) as usize)].hh_rh(); self.hc[crate::ix::U((0i32) as usize)] = __v1478; }
                                                                                        } else {
                                                                                            if ((*self.trie.at::<1100001>(crate::ix::U(((self.hyph_index).wrapping_add(c)) as usize))).b1() != c) {
                                                                                                self.hc[crate::ix::U((0i32) as usize)] = 0i32;
                                                                                            } else {
                                                                                                { let __v1479 = (*self.trie.at::<1100001>(crate::ix::U(((self.hyph_index).wrapping_add(c)) as usize))).b0(); self.hc[crate::ix::U((0i32) as usize)] = __v1479; }
                                                                                            }
                                                                                        }
                                                                                        if ((*self.hc.at::<66>(crate::ix::U((0i32) as usize))) != 0i32) {
                                                                                            if (((*self.hc.at::<66>(crate::ix::U((0i32) as usize))) == c) || (__av_eqtb[crate::ix::U(((29315i32) - 1) as usize)].int() > 0i32)) {
                                                                                                break 'l_done2_f;
                                                                                            } else {
                                                                                                break 'l_done1_f;
                                                                                            }
                                                                                        }
                                                                                    }
                                                                                    prev_s = s;
                                                                                    s = __av_mem[crate::ix::U((prev_s) as usize)].hh_rh();
                                                                                }
                                                                            }
                                                                        }
                                                                        self.hyf_char = (*self.hyphen_char.at::<9001>(crate::ix::U((self.hf) as usize)));
                                                                        if (self.hyf_char < 0i32) {
                                                                            break 'l_done1_f;
                                                                        }
                                                                        if (self.hyf_char > 255i32) {
                                                                            break 'l_done1_f;
                                                                        }
                                                                        self.ha = prev_s;
                                                                        // §1072
                                                                        if ((self.l_hyf).wrapping_add(self.r_hyf) > 63i32) {
                                                                            break 'l_done1_f;
                                                                        }
                                                                        // §1075
                                                                        self.hn = 0i32;
                                                                        while true {
                                                                            {
                                                                                if (s >= self.hi_mem_min) {
                                                                                    {
                                                                                        if (__av_mem[crate::ix::U((s) as usize)].hh_b0() != self.hf) {
                                                                                            break 'l_done3_f;
                                                                                        }
                                                                                        self.hyf_bchar = __av_mem[crate::ix::U((s) as usize)].hh_b1();
                                                                                        c = self.hyf_bchar;
                                                                                        if (self.hyph_index == 0i32) {
                                                                                            { let __v1480 = __av_eqtb[crate::ix::U((((lc_code_base).wrapping_add(c)) - 1) as usize)].hh_rh(); self.hc[crate::ix::U((0i32) as usize)] = __v1480; }
                                                                                        } else {
                                                                                            if ((*self.trie.at::<1100001>(crate::ix::U(((self.hyph_index).wrapping_add(c)) as usize))).b1() != c) {
                                                                                                self.hc[crate::ix::U((0i32) as usize)] = 0i32;
                                                                                            } else {
                                                                                                { let __v1481 = (*self.trie.at::<1100001>(crate::ix::U(((self.hyph_index).wrapping_add(c)) as usize))).b0(); self.hc[crate::ix::U((0i32) as usize)] = __v1481; }
                                                                                            }
                                                                                        }
                                                                                        if ((*self.hc.at::<66>(crate::ix::U((0i32) as usize))) == 0i32) {
                                                                                            break 'l_done3_f;
                                                                                        }
                                                                                        if (self.hn == 63i32) {
                                                                                            break 'l_done3_f;
                                                                                        }
                                                                                        self.hb = s;
                                                                                        self.hn = (self.hn).wrapping_add(1i32);
                                                                                        self.hu[crate::ix::U((self.hn) as usize)] = c;
                                                                                        { let __ix1482 = self.hn; let __v1483 = (*self.hc.at::<66>(crate::ix::U((0i32) as usize))); self.hc[crate::ix::U((__ix1482) as usize)] = __v1483; }
                                                                                        self.hyf_bchar = non_char;
                                                                                    }
                                                                                } else {
                                                                                    if (__av_mem[crate::ix::U((s) as usize)].hh_b0() == ligature_node) {
                                                                                        // §1076
                                                                                        {
                                                                                            if (__av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_b0() != self.hf) {
                                                                                                break 'l_done3_f;
                                                                                            }
                                                                                            j = self.hn;
                                                                                            q = __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_rh();
                                                                                            if (q > null) {
                                                                                                self.hyf_bchar = __av_mem[crate::ix::U((q) as usize)].hh_b1();
                                                                                            }
                                                                                            while (q > null) {
                                                                                                {
                                                                                                    c = __av_mem[crate::ix::U((q) as usize)].hh_b1();
                                                                                                    if (self.hyph_index == 0i32) {
                                                                                                        { let __v1484 = __av_eqtb[crate::ix::U((((lc_code_base).wrapping_add(c)) - 1) as usize)].hh_rh(); self.hc[crate::ix::U((0i32) as usize)] = __v1484; }
                                                                                                    } else {
                                                                                                        if ((*self.trie.at::<1100001>(crate::ix::U(((self.hyph_index).wrapping_add(c)) as usize))).b1() != c) {
                                                                                                            self.hc[crate::ix::U((0i32) as usize)] = 0i32;
                                                                                                        } else {
                                                                                                            { let __v1485 = (*self.trie.at::<1100001>(crate::ix::U(((self.hyph_index).wrapping_add(c)) as usize))).b0(); self.hc[crate::ix::U((0i32) as usize)] = __v1485; }
                                                                                                        }
                                                                                                    }
                                                                                                    if ((*self.hc.at::<66>(crate::ix::U((0i32) as usize))) == 0i32) {
                                                                                                        break 'l_done3_f;
                                                                                                    }
                                                                                                    if (j == 63i32) {
                                                                                                        break 'l_done3_f;
                                                                                                    }
                                                                                                    j = (j).wrapping_add(1i32);
                                                                                                    self.hu[crate::ix::U((j) as usize)] = c;
                                                                                                    { let __v1486 = (*self.hc.at::<66>(crate::ix::U((0i32) as usize))); self.hc[crate::ix::U((j) as usize)] = __v1486; }
                                                                                                    q = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                                                                                                }
                                                                                            }
                                                                                            self.hb = s;
                                                                                            self.hn = j;
                                                                                            if (((__av_mem[crate::ix::U((s) as usize)].hh_b1()) % 2) != 0) {
                                                                                                self.hyf_bchar = (*self.font_bchar.at::<9001>(crate::ix::U((self.hf) as usize)));
                                                                                            } else {
                                                                                                self.hyf_bchar = non_char;
                                                                                            }
                                                                                        }
                                                                                    } else {
                                                                                        // §1075
                                                                                        if ((__av_mem[crate::ix::U((s) as usize)].hh_b0() == kern_node) && (__av_mem[crate::ix::U((s) as usize)].hh_b1() == normal)) {
                                                                                            {
                                                                                                self.hb = s;
                                                                                                self.hyf_bchar = (*self.font_bchar.at::<9001>(crate::ix::U((self.hf) as usize)));
                                                                                            }
                                                                                        } else {
                                                                                            break 'l_done3_f;
                                                                                        }
                                                                                    }
                                                                                }
                                                                                s = __av_mem[crate::ix::U((s) as usize)].hh_rh();
                                                                            }
                                                                        }
                                                                    }
                                                                    // §1077
                                                                    if (self.hn < (self.l_hyf).wrapping_add(self.r_hyf)) {
                                                                        break 'l_done1_f;
                                                                    }
                                                                    while true {
                                                                        {
                                                                            if (!(s >= self.hi_mem_min)) {
                                                                                match __av_mem[crate::ix::U((s) as usize)].hh_b0() {
                                                                                    ligature_node => {
                                                                                    }
                                                                                    kern_node => {
                                                                                        if (__av_mem[crate::ix::U((s) as usize)].hh_b1() != normal) {
                                                                                            break 'l_done4_f;
                                                                                        }
                                                                                    }
                                                                                    whatsit_node | glue_node | penalty_node | ins_node | adjust_node | mark_node => {
                                                                                        break 'l_done4_f;
                                                                                    }
                                                                                    math_node => {
                                                                                        if (__av_mem[crate::ix::U((s) as usize)].hh_b1() >= L_code) {
                                                                                            break 'l_done4_f;
                                                                                        } else {
                                                                                            break 'l_done1_f;
                                                                                        }
                                                                                    }
                                                                                    _ => {
                                                                                        break 'l_done1_f;
                                                                                    }
                                                                                }
                                                                            }
                                                                            s = __av_mem[crate::ix::U((s) as usize)].hh_rh();
                                                                        }
                                                                    }
                                                                }
                                                                // §1072
                                                                self.dl_hyph_begin(self.ha);
                                                                self.hyphenate();
                                                                self.dl_hyph_end();
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    kern_node => {
                                        // §1043
                                        if (__av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1() == explicit) {
                                            {
                                                if ((!(__av_mem[crate::ix::U((self.cur_p) as usize)].hh_rh() >= self.hi_mem_min)) && self.auto_breaking) {
                                                    if (__av_mem[crate::ix::U((__av_mem[crate::ix::U((self.cur_p) as usize)].hh_rh()) as usize)].hh_b0() == glue_node) {
                                                        self.try_break(0i32, unhyphenated);
                                                    }
                                                }
                                                { let __v1487 = ((*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1487; }
                                            }
                                        } else {
                                            {
                                                { let __v1488 = ((*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1488; }
                                                if ((__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) && (__av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1() == normal)) {
                                                    {
                                                        { let __v1489 = ((*self.active_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_add(self.kern_stretch(self.cur_p)); self.active_width[crate::ix::U(((7i32) - 1) as usize)] = __v1489; }
                                                        { let __v1490 = ((*self.active_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_add(self.kern_shrink(self.cur_p)); self.active_width[crate::ix::U(((8i32) - 1) as usize)] = __v1490; }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    ligature_node => {
                                        {
                                            f = __av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_b0();
                                            { let __v1491 = ((*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add({ let __s1493 = (((*self.width_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add({ let __s1492 = (((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(self.effective_char(true, f, __av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_b1()))) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1492))) }.qqqq_b0())) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1493))) }.int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1491; }
                                            if ((__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) && self.check_expand_pars(f)) {
                                                {
                                                    self.prev_char_p = self.cur_p;
                                                    { let __v1494 = ((*self.active_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_add(self.char_stretch(f, __av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_b1())); self.active_width[crate::ix::U(((7i32) - 1) as usize)] = __v1494; }
                                                    { let __v1495 = ((*self.active_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_add(self.char_shrink(f, __av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_b1())); self.active_width[crate::ix::U(((8i32) - 1) as usize)] = __v1495; }
                                                }
                                            }
                                        }
                                    }
                                    disc_node => {
                                        // §1046
                                        {
                                            s = __av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_lh();
                                            self.disc_width[crate::ix::U(((1i32) - 1) as usize)] = 0i32;
                                            if (__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) {
                                                {
                                                    self.disc_width[crate::ix::U(((7i32) - 1) as usize)] = 0i32;
                                                    self.disc_width[crate::ix::U(((8i32) - 1) as usize)] = 0i32;
                                                }
                                            }
                                            if (s == null) {
                                                self.try_break(__av_eqtb[crate::ix::U(((29281i32) - 1) as usize)].int(), hyphenated);
                                            } else {
                                                {
                                                    loop {
                                                        // §1047
                                                        if (s >= self.hi_mem_min) {
                                                            {
                                                                f = __av_mem[crate::ix::U((s) as usize)].hh_b0();
                                                                { let __v1496 = ((*self.disc_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add({ let __s1498 = (((*self.width_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add({ let __s1497 = (((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(self.effective_char(true, f, __av_mem[crate::ix::U((s) as usize)].hh_b1()))) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1497))) }.qqqq_b0())) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1498))) }.int()); self.disc_width[crate::ix::U(((1i32) - 1) as usize)] = __v1496; }
                                                                if ((__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) && self.check_expand_pars(f)) {
                                                                    {
                                                                        self.prev_char_p = s;
                                                                        { let __v1499 = ((*self.disc_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_add(self.char_stretch(f, __av_mem[crate::ix::U((s) as usize)].hh_b1())); self.disc_width[crate::ix::U(((7i32) - 1) as usize)] = __v1499; }
                                                                        { let __v1500 = ((*self.disc_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_add(self.char_shrink(f, __av_mem[crate::ix::U((s) as usize)].hh_b1())); self.disc_width[crate::ix::U(((8i32) - 1) as usize)] = __v1500; }
                                                                    }
                                                                }
                                                            }
                                                        } else {
                                                            match __av_mem[crate::ix::U((s) as usize)].hh_b0() {
                                                                ligature_node => {
                                                                    {
                                                                        f = __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_b0();
                                                                        { let __v1501 = ((*self.disc_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add({ let __s1503 = (((*self.width_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add({ let __s1502 = (((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(self.effective_char(true, f, __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_b1()))) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1502))) }.qqqq_b0())) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1503))) }.int()); self.disc_width[crate::ix::U(((1i32) - 1) as usize)] = __v1501; }
                                                                        if ((__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) && self.check_expand_pars(f)) {
                                                                            {
                                                                                self.prev_char_p = s;
                                                                                { let __v1504 = ((*self.disc_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_add(self.char_stretch(f, __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_b1())); self.disc_width[crate::ix::U(((7i32) - 1) as usize)] = __v1504; }
                                                                                { let __v1505 = ((*self.disc_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_add(self.char_shrink(f, __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_b1())); self.disc_width[crate::ix::U(((8i32) - 1) as usize)] = __v1505; }
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                                hlist_node | vlist_node | rule_node | kern_node => {
                                                                    {
                                                                        { let __v1506 = ((*self.disc_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].int()); self.disc_width[crate::ix::U(((1i32) - 1) as usize)] = __v1506; }
                                                                        if (((__av_mem[crate::ix::U((s) as usize)].hh_b0() == kern_node) && (__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32)) && (__av_mem[crate::ix::U((s) as usize)].hh_b1() == normal)) {
                                                                            {
                                                                                { let __v1507 = ((*self.disc_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_add(self.kern_stretch(s)); self.disc_width[crate::ix::U(((7i32) - 1) as usize)] = __v1507; }
                                                                                { let __v1508 = ((*self.disc_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_add(self.kern_shrink(s)); self.disc_width[crate::ix::U(((8i32) - 1) as usize)] = __v1508; }
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                                _ => {
                                                                    self.confusion(1364i32);
                                                                }
                                                            }
                                                        }
                                                        // §1046
                                                        s = __av_mem[crate::ix::U((s) as usize)].hh_rh();
                                                        if (s == null) { break; }
                                                    }
                                                    { let __v1509 = ((*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add((*self.disc_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1509; }
                                                    if (__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) {
                                                        {
                                                            { let __v1510 = ((*self.active_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_add((*self.disc_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))); self.active_width[crate::ix::U(((7i32) - 1) as usize)] = __v1510; }
                                                            { let __v1511 = ((*self.active_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_add((*self.disc_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))); self.active_width[crate::ix::U(((8i32) - 1) as usize)] = __v1511; }
                                                        }
                                                    }
                                                    self.try_break(__av_eqtb[crate::ix::U(((29280i32) - 1) as usize)].int(), hyphenated);
                                                    { let __v1512 = ((*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_sub((*self.disc_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1512; }
                                                    if (__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) {
                                                        {
                                                            { let __v1513 = ((*self.active_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_sub((*self.disc_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))); self.active_width[crate::ix::U(((7i32) - 1) as usize)] = __v1513; }
                                                            { let __v1514 = ((*self.active_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_sub((*self.disc_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))); self.active_width[crate::ix::U(((8i32) - 1) as usize)] = __v1514; }
                                                        }
                                                    }
                                                }
                                            }
                                            r = __av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1();
                                            s = __av_mem[crate::ix::U((self.cur_p) as usize)].hh_rh();
                                            while (r > 0i32) {
                                                {
                                                    // §1048
                                                    if (s >= self.hi_mem_min) {
                                                        {
                                                            f = __av_mem[crate::ix::U((s) as usize)].hh_b0();
                                                            { let __v1515 = ((*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add({ let __s1517 = (((*self.width_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add({ let __s1516 = (((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(self.effective_char(true, f, __av_mem[crate::ix::U((s) as usize)].hh_b1()))) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1516))) }.qqqq_b0())) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1517))) }.int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1515; }
                                                            if ((__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) && self.check_expand_pars(f)) {
                                                                {
                                                                    self.prev_char_p = s;
                                                                    { let __v1518 = ((*self.active_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_add(self.char_stretch(f, __av_mem[crate::ix::U((s) as usize)].hh_b1())); self.active_width[crate::ix::U(((7i32) - 1) as usize)] = __v1518; }
                                                                    { let __v1519 = ((*self.active_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_add(self.char_shrink(f, __av_mem[crate::ix::U((s) as usize)].hh_b1())); self.active_width[crate::ix::U(((8i32) - 1) as usize)] = __v1519; }
                                                                }
                                                            }
                                                        }
                                                    } else {
                                                        match __av_mem[crate::ix::U((s) as usize)].hh_b0() {
                                                            ligature_node => {
                                                                {
                                                                    f = __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_b0();
                                                                    { let __v1520 = ((*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add({ let __s1522 = (((*self.width_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add({ let __s1521 = (((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(self.effective_char(true, f, __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_b1()))) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1521))) }.qqqq_b0())) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1522))) }.int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1520; }
                                                                    if ((__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32) && self.check_expand_pars(f)) {
                                                                        {
                                                                            self.prev_char_p = s;
                                                                            { let __v1523 = ((*self.active_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_add(self.char_stretch(f, __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_b1())); self.active_width[crate::ix::U(((7i32) - 1) as usize)] = __v1523; }
                                                                            { let __v1524 = ((*self.active_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_add(self.char_shrink(f, __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_b1())); self.active_width[crate::ix::U(((8i32) - 1) as usize)] = __v1524; }
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                            hlist_node | vlist_node | rule_node | kern_node => {
                                                                {
                                                                    { let __v1525 = ((*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1525; }
                                                                    if (((__av_mem[crate::ix::U((s) as usize)].hh_b0() == kern_node) && (__av_eqtb[crate::ix::U(((29360i32) - 1) as usize)].int() > 1i32)) && (__av_mem[crate::ix::U((s) as usize)].hh_b1() == normal)) {
                                                                        {
                                                                            { let __v1526 = ((*self.active_width.at::<8>(crate::ix::U(((7i32) - 1) as usize)))).wrapping_add(self.kern_stretch(s)); self.active_width[crate::ix::U(((7i32) - 1) as usize)] = __v1526; }
                                                                            { let __v1527 = ((*self.active_width.at::<8>(crate::ix::U(((8i32) - 1) as usize)))).wrapping_add(self.kern_shrink(s)); self.active_width[crate::ix::U(((8i32) - 1) as usize)] = __v1527; }
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                            _ => {
                                                                self.confusion(1365i32);
                                                            }
                                                        }
                                                    }
                                                    // §1046
                                                    r = (r).wrapping_sub(1i32);
                                                    s = __av_mem[crate::ix::U((s) as usize)].hh_rh();
                                                }
                                            }
                                            self.prev_p = self.cur_p;
                                            self.cur_p = s;
                                            break 'l_done5_f;
                                        }
                                    }
                                    math_node => {
                                        // §1043
                                        {
                                            if (__av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1() < L_code) {
                                                self.auto_breaking = (((__av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1()) % 2) != 0);
                                            }
                                            {
                                                if ((!(__av_mem[crate::ix::U((self.cur_p) as usize)].hh_rh() >= self.hi_mem_min)) && self.auto_breaking) {
                                                    if (__av_mem[crate::ix::U((__av_mem[crate::ix::U((self.cur_p) as usize)].hh_rh()) as usize)].hh_b0() == glue_node) {
                                                        self.try_break(0i32, unhyphenated);
                                                    }
                                                }
                                                { let __v1528 = ((*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1528; }
                                            }
                                        }
                                    }
                                    penalty_node => {
                                        self.try_break(__av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].int(), unhyphenated);
                                    }
                                    mark_node | ins_node | adjust_node => {
                                    }
                                    _ => {
                                        self.confusion(1363i32);
                                    }
                                }
                                self.prev_p = self.cur_p;
                                self.cur_p = __av_mem[crate::ix::U((self.cur_p) as usize)].hh_rh();
                            }
                        }
                    }
                    // §1040
                    if (self.cur_p == null) {
                        // §1050
                        {
                            self.try_break((10000i32).wrapping_neg(), hyphenated);
                            if (__av_mem[crate::ix::U((active) as usize)].hh_rh() != last_active) {
                                {
                                    // §1051
                                    r = __av_mem[crate::ix::U((active) as usize)].hh_rh();
                                    self.fewest_demerits = awful_bad;
                                    loop {
                                        if (__av_mem[crate::ix::U((r) as usize)].hh_b0() != delta_node) {
                                            if (__av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].int() < self.fewest_demerits) {
                                                {
                                                    self.fewest_demerits = __av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].int();
                                                    self.best_bet = r;
                                                }
                                            }
                                        }
                                        r = __av_mem[crate::ix::U((r) as usize)].hh_rh();
                                        if (r == last_active) { break; }
                                    }
                                    self.best_line = __av_mem[crate::ix::U(((self.best_bet).wrapping_add(1i32)) as usize)].hh_lh();
                                    // §1050
                                    if (__av_eqtb[crate::ix::U(((29296i32) - 1) as usize)].int() == 0i32) {
                                        break 'l_done_f;
                                    }
                                    // §1052
                                    {
                                        r = __av_mem[crate::ix::U((active) as usize)].hh_rh();
                                        self.actual_looseness = 0i32;
                                        loop {
                                            if (__av_mem[crate::ix::U((r) as usize)].hh_b0() != delta_node) {
                                                {
                                                    self.line_diff = (__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].hh_lh()).wrapping_sub(self.best_line);
                                                    if (((self.line_diff < self.actual_looseness) && (__av_eqtb[crate::ix::U(((29296i32) - 1) as usize)].int() <= self.line_diff)) || ((self.line_diff > self.actual_looseness) && (__av_eqtb[crate::ix::U(((29296i32) - 1) as usize)].int() >= self.line_diff))) {
                                                        {
                                                            self.best_bet = r;
                                                            self.actual_looseness = self.line_diff;
                                                            self.fewest_demerits = __av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].int();
                                                        }
                                                    } else {
                                                        if ((self.line_diff == self.actual_looseness) && (__av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].int() < self.fewest_demerits)) {
                                                            {
                                                                self.best_bet = r;
                                                                self.fewest_demerits = __av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].int();
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                            r = __av_mem[crate::ix::U((r) as usize)].hh_rh();
                                            if (r == last_active) { break; }
                                        }
                                        self.best_line = __av_mem[crate::ix::U(((self.best_bet).wrapping_add(1i32)) as usize)].hh_lh();
                                    }
                                    // §1050
                                    if ((self.actual_looseness == __av_eqtb[crate::ix::U(((29296i32) - 1) as usize)].int()) || self.final_pass) {
                                        break 'l_done_f;
                                    }
                                }
                            }
                        }
                    }
                    // §1042
                    q = __av_mem[crate::ix::U((active) as usize)].hh_rh();
                    while (q != last_active) {
                        {
                            self.cur_p = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                            if (__av_mem[crate::ix::U((q) as usize)].hh_b0() == delta_node) {
                                self.free_node(q, delta_node_size);
                            } else {
                                self.free_node(q, self.active_node_size);
                            }
                            q = self.cur_p;
                        }
                    }
                    q = self.passive;
                    while (q != null) {
                        {
                            self.cur_p = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                            self.free_node(q, passive_node_size);
                            q = self.cur_p;
                        }
                    }
                    // §1040
                    if (!self.second_pass) {
                        {
                            if (__av_eqtb[crate::ix::U(((29309i32) - 1) as usize)].int() > 0i32) {
                                self.print_nl(1361i32);
                            }
                            self.threshold = __av_eqtb[crate::ix::U(((29278i32) - 1) as usize)].int();
                            self.second_pass = true;
                            self.final_pass = (__av_eqtb[crate::ix::U(((29923i32) - 1) as usize)].int() <= 0i32);
                        }
                    } else {
                        {
                            if (__av_eqtb[crate::ix::U(((29309i32) - 1) as usize)].int() > 0i32) {
                                self.print_nl(1362i32);
                            }
                            { let __v1529 = ((*self.background.at::<8>(crate::ix::U(((2i32) - 1) as usize)))).wrapping_add(__av_eqtb[crate::ix::U(((29923i32) - 1) as usize)].int()); self.background[crate::ix::U(((2i32) - 1) as usize)] = __v1529; }
                            self.final_pass = true;
                        }
                    }
                }
            }
        }
        if (__av_eqtb[crate::ix::U(((29309i32) - 1) as usize)].int() > 0i32) {
            {
                self.end_diagnostic(true);
                self.normalize_selector();
            }
        }
        if self.do_last_line_fit {
            // §1854
            if (__av_mem[crate::ix::U(((self.best_bet).wrapping_add(3i32)) as usize)].int() == 0i32) {
                self.do_last_line_fit = false;
            } else {
                {
                    q = self.new_spec(__av_mem[crate::ix::U(((self.last_line_fill).wrapping_add(1i32)) as usize)].hh_lh());
                    self.delete_glue_ref(__av_mem[crate::ix::U(((self.last_line_fill).wrapping_add(1i32)) as usize)].hh_lh());
                    { let __v1530 = ((__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int()).wrapping_add(__av_mem[crate::ix::U(((self.best_bet).wrapping_add(3i32)) as usize)].int())).wrapping_sub(__av_mem[crate::ix::U(((self.best_bet).wrapping_add(4i32)) as usize)].int()); __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_int(__v1530); }
                    __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].set_int(0i32);
                    { let __ix1531 = (self.last_line_fill).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1531) as usize)].set_hh_lh(q); }
                }
            }
        }
        // §1053
        self.post_line_break(d);
        // §1042
        q = __av_mem[crate::ix::U((active) as usize)].hh_rh();
        while (q != last_active) {
            {
                self.cur_p = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                if (__av_mem[crate::ix::U((q) as usize)].hh_b0() == delta_node) {
                    self.free_node(q, delta_node_size);
                } else {
                    self.free_node(q, self.active_node_size);
                }
                q = self.cur_p;
            }
        }
        q = self.passive;
        while (q != null) {
            {
                self.cur_p = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                self.free_node(q, passive_node_size);
                q = self.cur_p;
            }
        }
        // §992
        self.pack_begin_line = 0i32;
    }

    /// The `eTeX_enabled` function simply returns its first argument as
    /// result.  This argument is `true` if an optional \eTeX\ feature is
    /// currently enabled; otherwise, if the argument is `false`, the function
    /// gives an error message.
    /// @<Declare \eTeX\ procedures for use...
    // §1657
    pub fn eTeX_enabled(&mut self, mut b: bool, mut j: quarterword, mut k: halfword) -> bool {
        let mut eTeX_enabled: bool = false;
        if (!b) {
            {
                {
                    self.dg_mark();
                    if (self.interaction == error_stop_mode) {
                    }
                    if self.file_line_error_style_p {
                        self.print_file_line();
                    } else {
                        self.print_nl(264i32);
                    }
                    self.print(792i32);
                }
                self.print_cmd_chr(j, k);
                {
                    self.help_ptr = 1i32;
                    self.help_line[crate::ix::U((0i32) as usize)] = 1995i32;
                }
                self.error();
            }
        }
        eTeX_enabled = b;
        eTeX_enabled
    }

    /// The modifications of \TeX\ required for the display produced by the
    /// `show_save_groups` procedure were first discussed by Donald~E. Knuth in
    /// {\sl TUGboat\/} {\bf 11}, 165--170 and 499--511, 1990.
    /// In order to understand a group type we also have to know its mode.
    /// Since unrestricted horizontal modes are not associated with grouping,
    /// they are skipped when traversing the semantic nest.
    /// @<Declare \eTeX\ procedures for use...
    // §1680
    pub fn show_save_groups(&mut self) {
        let mut p: i32 = 0; // §1680
        let mut m: i32 = 0; // §1680
        let mut v: save_pointer = 0; // §1680
        let mut l: quarterword = 0; // §1680
        let mut c: group_code = 0; // §1680
        let mut a: i32 = 0; // §1680
        let mut i: i32 = 0; // §1680
        let mut j: quarterword = 0; // §1680
        let mut s: str_number = 0; // §1680
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_done_f: {
            p = self.nest_ptr;
            { let __v1532 = self.cur_list; self.nest[crate::ix::U((p) as usize)] = __v1532; }
            v = self.save_ptr;
            l = self.cur_level;
            c = self.cur_group;
            self.save_ptr = self.cur_boundary;
            self.cur_level = (self.cur_level).wrapping_sub(1i32);
            a = 1i32;
            self.print_nl(345i32);
            self.print_ln();
            while true {
                {
                    'l_found_f: {
                        'l_found2_f: {
                            'l_found1_f: {
                                self.print_nl(380i32);
                                self.print_group(true);
                                if (self.cur_group == bottom_level) {
                                    break 'l_done_f;
                                }
                                loop {
                                    m = (*self.nest.at::<1001>(crate::ix::U((p) as usize))).mode_field;
                                    if (p > 0i32) {
                                        p = (p).wrapping_sub(1i32);
                                    } else {
                                        m = vmode;
                                    }
                                    if (m != hmode) { break; }
                                }
                                self.print(286i32);
                                match self.cur_group {
                                    simple_group => {
                                        {
                                            p = (p).wrapping_add(1i32);
                                            break 'l_found2_f;
                                        }
                                    }
                                    hbox_group | adjusted_hbox_group => {
                                        s = 1486i32;
                                    }
                                    vbox_group => {
                                        s = 1396i32;
                                    }
                                    vtop_group => {
                                        s = 1485i32;
                                    }
                                    align_group => {
                                        if (a == 0i32) {
                                            {
                                                if (m == (1i32).wrapping_neg()) {
                                                    s = 608i32;
                                                } else {
                                                    s = 627i32;
                                                }
                                                a = 1i32;
                                                break 'l_found1_f;
                                            }
                                        } else {
                                            {
                                                if (a == 1i32) {
                                                    self.print(2034i32);
                                                } else {
                                                    self.print_esc(1322i32);
                                                }
                                                if (p >= a) {
                                                    p = (p).wrapping_sub(a);
                                                }
                                                a = 0i32;
                                                break 'l_found_f;
                                            }
                                        }
                                    }
                                    no_align_group => {
                                        {
                                            p = (p).wrapping_add(1i32);
                                            a = (1i32).wrapping_neg();
                                            self.print_esc(615i32);
                                            break 'l_found2_f;
                                        }
                                    }
                                    output_group => {
                                        {
                                            self.print_esc(415i32);
                                            break 'l_found_f;
                                        }
                                    }
                                    math_group => {
                                        break 'l_found2_f;
                                    }
                                    disc_group | math_choice_group => {
                                        {
                                            if (self.cur_group == disc_group) {
                                                self.print_esc(358i32);
                                            } else {
                                                self.print_esc(613i32);
                                            }
                                            {
                                                let __for_end_11 = 3i32;
                                                i = 1i32;
                                                while i <= __for_end_11 {
                                                    if (i <= (*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_sub(2i32)) as usize))).int()) {
                                                        self.print(1282i32);
                                                    }
                                                    i = i.wrapping_add(1);
                                                }
                                            }
                                            break 'l_found2_f;
                                        }
                                    }
                                    insert_group => {
                                        {
                                            if ((*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_sub(2i32)) as usize))).int() == 255i32) {
                                                self.print_esc(361i32);
                                            } else {
                                                {
                                                    self.print_esc(337i32);
                                                    self.print_int((((*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_sub(2i32)) as usize))).int()) as i64));
                                                }
                                            }
                                            break 'l_found2_f;
                                        }
                                    }
                                    vcenter_group => {
                                        {
                                            s = 628i32;
                                            break 'l_found1_f;
                                        }
                                    }
                                    semi_simple_group => {
                                        {
                                            p = (p).wrapping_add(1i32);
                                            self.print_esc(597i32);
                                            break 'l_found_f;
                                        }
                                    }
                                    math_shift_group => {
                                        {
                                            if (m == mmode) {
                                                self.print_char(36i32);
                                            } else {
                                                if ((*self.nest.at::<1001>(crate::ix::U((p) as usize))).mode_field == mmode) {
                                                    {
                                                        self.print_cmd_chr(eq_no, (*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_sub(2i32)) as usize))).int());
                                                        break 'l_found_f;
                                                    }
                                                }
                                            }
                                            self.print_char(36i32);
                                            break 'l_found_f;
                                        }
                                    }
                                    math_left_group => {
                                        {
                                            if (__av_mem[crate::ix::U(((*self.nest.at::<1001>(crate::ix::U(((p).wrapping_add(1i32)) as usize))).eTeX_aux_field) as usize)].hh_b0() == left_noad) {
                                                self.print_esc(1298i32);
                                            } else {
                                                self.print_esc(1300i32);
                                            }
                                            break 'l_found_f;
                                        }
                                    }
                                    _ => {}
                                }
                                // §1682
                                i = (*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_sub(4i32)) as usize))).int();
                                if (i != 0i32) {
                                    if (i < box_flag) {
                                        {
                                            if (((*self.nest.at::<1001>(crate::ix::U((p) as usize))).mode_field).wrapping_abs() == vmode) {
                                                j = hmove;
                                            } else {
                                                j = vmove;
                                            }
                                            if (i > 0i32) {
                                                self.print_cmd_chr(j, 0i32);
                                            } else {
                                                self.print_cmd_chr(j, 1i32);
                                            }
                                            self.print_scaled((i).wrapping_abs());
                                            self.print(312i32);
                                        }
                                    } else {
                                        if (i < ship_out_flag) {
                                            {
                                                if (i >= global_box_flag) {
                                                    {
                                                        self.print_esc(1603i32);
                                                        i = (i).wrapping_sub(32768i32);
                                                    }
                                                }
                                                self.print_esc(625i32);
                                                self.print_int((((i).wrapping_sub(1073741824i32)) as i64));
                                                self.print_char(61i32);
                                            }
                                        } else {
                                            self.print_cmd_chr(leader_ship, (i).wrapping_sub(1073807261i32));
                                        }
                                    }
                                }
                            }
                            // §1680
                            self.print_esc(s);
                            // §1681
                            if ((*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_sub(2i32)) as usize))).int() != 0i32) {
                                {
                                    self.print_char(32i32);
                                    if ((*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_sub(3i32)) as usize))).int() == exactly) {
                                        self.print(1258i32);
                                    } else {
                                        self.print(1259i32);
                                    }
                                    self.print_scaled((*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_sub(2i32)) as usize))).int());
                                    self.print(312i32);
                                }
                            }
                        }
                        // §1680
                        self.print_char(123i32);
                    }
                    self.print_char(41i32);
                    self.cur_level = (self.cur_level).wrapping_sub(1i32);
                    self.cur_group = (*self.save_stack.at::<200001>(crate::ix::U((self.save_ptr) as usize))).hh_b1();
                    self.save_ptr = (*self.save_stack.at::<200001>(crate::ix::U((self.save_ptr) as usize))).hh_rh();
                }
            }
        }
        self.save_ptr = v;
        self.cur_level = l;
        self.cur_group = c;
    }

    /// We have now completed the hyphenation routine, so the `line_break` procedure
    /// is finished at last. Since the hyphenation exception table is fresh in our
    /// minds, it's a good time to deal with the routine that adds new entries to it.
    /// When \TeX\ has scanned `\.{\\hyphenation}', it calls on a procedure named
    /// `new_hyph_exceptions` to do the right thing.
    // §1112
    pub fn new_hyph_exceptions(&mut self) {
        let mut n: i32 = 0; // §1112
        let mut j: i32 = 0; // §1112
        let mut h: hyph_pointer = 0; // §1112
        let mut k: str_number = 0; // §1112
        let mut p: halfword = 0; // §1112
        let mut q: halfword = 0; // §1112
        let mut s: str_number = 0; // §1112
        let mut t: str_number = 0; // §1112
        let mut u: pool_pointer = 0; // §1112
        let mut v: pool_pointer = 0; // §1112
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            'l_not_found1_f: {
                self.scan_left_brace();
                if (__av_eqtb[crate::ix::U(((29327i32) - 1) as usize)].int() <= 0i32) {
                    self.cur_lang = 0i32;
                } else {
                    if (__av_eqtb[crate::ix::U(((29327i32) - 1) as usize)].int() > 255i32) {
                        self.cur_lang = 0i32;
                    } else {
                        self.cur_lang = __av_eqtb[crate::ix::U(((29327i32) - 1) as usize)].int();
                    }
                }
                if self.trie_not_ready {
                    {
                        self.hyph_index = 0i32;
                        break 'l_not_found1_f;
                    }
                }
                if ((*self.trie.at::<1100001>(crate::ix::U(((self.hyph_start).wrapping_add(self.cur_lang)) as usize))).b1() != self.cur_lang) {
                    self.hyph_index = 0i32;
                } else {
                    self.hyph_index = (*self.trie.at::<1100001>(crate::ix::U(((self.hyph_start).wrapping_add(self.cur_lang)) as usize))).rh();
                }
            }
            n = 0i32;
            // §1113
            p = null;
            while true {
                {
                    self.get_x_token();
                    'l_reswitch_b: loop {
                        match self.cur_cmd {
                            letter | other_char | char_given => {
                                // §1115
                                if (self.cur_chr == 45i32) {
                                    // §1116
                                    {
                                        if (n < 63i32) {
                                            {
                                                q = self.get_avail();
                                                __av_mem[crate::ix::U((q) as usize)].set_hh_rh(p);
                                                __av_mem[crate::ix::U((q) as usize)].set_hh_lh(n);
                                                p = q;
                                            }
                                        }
                                    }
                                } else {
                                    // §1115
                                    {
                                        if (self.hyph_index == 0i32) {
                                            { let __v1533 = __av_eqtb[crate::ix::U((((lc_code_base).wrapping_add(self.cur_chr)) - 1) as usize)].hh_rh(); self.hc[crate::ix::U((0i32) as usize)] = __v1533; }
                                        } else {
                                            if ((*self.trie.at::<1100001>(crate::ix::U(((self.hyph_index).wrapping_add(self.cur_chr)) as usize))).b1() != self.cur_chr) {
                                                self.hc[crate::ix::U((0i32) as usize)] = 0i32;
                                            } else {
                                                { let __v1534 = (*self.trie.at::<1100001>(crate::ix::U(((self.hyph_index).wrapping_add(self.cur_chr)) as usize))).b0(); self.hc[crate::ix::U((0i32) as usize)] = __v1534; }
                                            }
                                        }
                                        if ((*self.hc.at::<66>(crate::ix::U((0i32) as usize))) == 0i32) {
                                            {
                                                {
                                                    self.dg_mark();
                                                    if (self.interaction == error_stop_mode) {
                                                    }
                                                    if self.file_line_error_style_p {
                                                        self.print_file_line();
                                                    } else {
                                                        self.print_nl(264i32);
                                                    }
                                                    self.print(1372i32);
                                                }
                                                {
                                                    self.help_ptr = 2i32;
                                                    self.help_line[crate::ix::U((1i32) as usize)] = 1373i32;
                                                    self.help_line[crate::ix::U((0i32) as usize)] = 1374i32;
                                                }
                                                self.error();
                                            }
                                        } else {
                                            if (n < 63i32) {
                                                {
                                                    n = (n).wrapping_add(1i32);
                                                    { let __v1535 = (*self.hc.at::<66>(crate::ix::U((0i32) as usize))); self.hc[crate::ix::U((n) as usize)] = __v1535; }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            char_num => {
                                // §1113
                                {
                                    self.scan_char_num();
                                    self.cur_chr = self.cur_val;
                                    self.cur_cmd = char_given;
                                    continue 'l_reswitch_b;
                                }
                            }
                            spacer | right_brace => {
                                {
                                    if (n > 1i32) {
                                        // §1117
                                        {
                                            'l_found1_f: {
                                                n = (n).wrapping_add(1i32);
                                                { let __v1536 = self.cur_lang; self.hc[crate::ix::U((n) as usize)] = __v1536; }
                                                {
                                                    if ((self.pool_ptr).wrapping_add(n) > pool_size) {
                                                        self.overflow(259i32, (pool_size).wrapping_sub(self.init_pool_ptr));
                                                    }
                                                }
                                                h = 0i32;
                                                {
                                                    let __for_end_12 = n;
                                                    j = 1i32;
                                                    while j <= __for_end_12 {
                                                        {
                                                            h = (((h).wrapping_add(h)).wrapping_add((*self.hc.at::<66>(crate::ix::U((j) as usize)))) % hyph_size);
                                                            {
                                                                { let __ix1537 = self.pool_ptr; let __v1538 = (*self.hc.at::<66>(crate::ix::U((j) as usize))); self.str_pool[crate::ix::U((__ix1537) as usize)] = __v1538; }
                                                                self.pool_ptr = (self.pool_ptr).wrapping_add(1i32);
                                                            }
                                                        }
                                                        j = j.wrapping_add(1);
                                                    }
                                                }
                                                s = self.make_string();
                                                // §1118
                                                if (self.hyph_count == hyph_size) {
                                                    self.overflow(1375i32, hyph_size);
                                                }
                                                self.hyph_count = (self.hyph_count).wrapping_add(1i32);
                                                while ((*self.hyph_word.at::<8192>(crate::ix::U((h) as usize))) != 0i32) {
                                                    {
                                                        'l_not_found_f: {
                                                            'l_found_f: {
                                                                // §1119
                                                                k = (*self.hyph_word.at::<8192>(crate::ix::U((h) as usize)));
                                                                if (((*self.str_start.at::<500001>(crate::ix::U(((k).wrapping_add(1i32)) as usize)))).wrapping_sub((*self.str_start.at::<500001>(crate::ix::U((k) as usize)))) < ((*self.str_start.at::<500001>(crate::ix::U(((s).wrapping_add(1i32)) as usize)))).wrapping_sub((*self.str_start.at::<500001>(crate::ix::U((s) as usize))))) {
                                                                    break 'l_found_f;
                                                                }
                                                                if (((*self.str_start.at::<500001>(crate::ix::U(((k).wrapping_add(1i32)) as usize)))).wrapping_sub((*self.str_start.at::<500001>(crate::ix::U((k) as usize)))) > ((*self.str_start.at::<500001>(crate::ix::U(((s).wrapping_add(1i32)) as usize)))).wrapping_sub((*self.str_start.at::<500001>(crate::ix::U((s) as usize))))) {
                                                                    break 'l_not_found_f;
                                                                }
                                                                u = (*self.str_start.at::<500001>(crate::ix::U((k) as usize)));
                                                                v = (*self.str_start.at::<500001>(crate::ix::U((s) as usize)));
                                                                loop {
                                                                    if ((*self.str_pool.at::<6250001>(crate::ix::U((u) as usize))) < (*self.str_pool.at::<6250001>(crate::ix::U((v) as usize)))) {
                                                                        break 'l_found_f;
                                                                    }
                                                                    if ((*self.str_pool.at::<6250001>(crate::ix::U((u) as usize))) > (*self.str_pool.at::<6250001>(crate::ix::U((v) as usize)))) {
                                                                        break 'l_not_found_f;
                                                                    }
                                                                    u = (u).wrapping_add(1i32);
                                                                    v = (v).wrapping_add(1i32);
                                                                    if (u == (*self.str_start.at::<500001>(crate::ix::U(((k).wrapping_add(1i32)) as usize)))) { break; }
                                                                }
                                                                {
                                                                    self.str_ptr = (self.str_ptr).wrapping_sub(1i32);
                                                                    self.pool_ptr = (*self.str_start.at::<500001>(crate::ix::U((self.str_ptr) as usize)));
                                                                }
                                                                s = (*self.hyph_word.at::<8192>(crate::ix::U((h) as usize)));
                                                                self.hyph_count = (self.hyph_count).wrapping_sub(1i32);
                                                                break 'l_found1_f;
                                                            }
                                                            q = (*self.hyph_list.at::<8192>(crate::ix::U((h) as usize)));
                                                            self.hyph_list[crate::ix::U((h) as usize)] = p;
                                                            p = q;
                                                            t = (*self.hyph_word.at::<8192>(crate::ix::U((h) as usize)));
                                                            self.hyph_word[crate::ix::U((h) as usize)] = s;
                                                            s = t;
                                                        }
                                                        // §1118
                                                        if (h > 0i32) {
                                                            h = (h).wrapping_sub(1i32);
                                                        } else {
                                                            h = hyph_size;
                                                        }
                                                    }
                                                }
                                            }
                                            self.hyph_word[crate::ix::U((h) as usize)] = s;
                                            self.hyph_list[crate::ix::U((h) as usize)] = p;
                                        }
                                    }
                                    // §1113
                                    if (self.cur_cmd == right_brace) {
                                        break 'l_exit_f;
                                    }
                                    n = 0i32;
                                    p = null;
                                }
                            }
                            _ => {
                                // §1114
                                {
                                    {
                                        self.dg_mark();
                                        if (self.interaction == error_stop_mode) {
                                        }
                                        if self.file_line_error_style_p {
                                            self.print_file_line();
                                        } else {
                                            self.print_nl(264i32);
                                        }
                                        self.print(792i32);
                                    }
                                    self.print_esc(1368i32);
                                    self.print(1369i32);
                                    {
                                        self.help_ptr = 2i32;
                                        self.help_line[crate::ix::U((1i32) as usize)] = 1370i32;
                                        self.help_line[crate::ix::U((0i32) as usize)] = 1371i32;
                                    }
                                    self.error();
                                }
                            }
                        }
                        break 'l_reswitch_b;
                    }
                }
            }
        }
        // §1112
    }

    /// A subroutine called `prune_page_top` takes a pointer to a vlist and
    /// returns a pointer to a modified vlist in which all glue, kern, and penalty nodes
    /// have been deleted before the first box or rule node. However, the first
    /// box or rule is actually preceded by a newly created glue node designed so that
    /// the topmost baseline will be at distance `split_top_skip` from the top,
    /// whenever this is possible without backspacing.
    /// When the second argument `s` is `false` the deleted nodes are destroyed,
    /// otherwise they are collected in a list starting at `split_disc`.
    /// In this routine and those that follow, we make use of the fact that a
    /// vertical list contains no character nodes, hence the `type` field exists
    /// for each node in the list.
    // §1146
    pub fn prune_page_top(&mut self, mut p: halfword, mut s: bool) -> halfword {
        let mut prune_page_top: halfword = 0;
        let mut prev_p: halfword = 0; // §1146
        let mut q: halfword = 0; // §1146
        let mut r: halfword = 0; // §1146
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        prev_p = temp_head;
        __av_mem[crate::ix::U((temp_head) as usize)].set_hh_rh(p);
        while (p != null) {
            match __av_mem[crate::ix::U((p) as usize)].hh_b0() {
                hlist_node | vlist_node | rule_node => {
                    // §1147
                    {
                        q = self.new_skip_param(split_top_skip_code);
                        __av_mem[crate::ix::U((prev_p) as usize)].set_hh_rh(q);
                        __av_mem[crate::ix::U((q) as usize)].set_hh_rh(p);
                        if (__av_mem[crate::ix::U(((self.temp_ptr).wrapping_add(1i32)) as usize)].int() > __av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int()) {
                            { let __ix1539 = (self.temp_ptr).wrapping_add(1i32); let __v1540 = (__av_mem[crate::ix::U(((self.temp_ptr).wrapping_add(1i32)) as usize)].int()).wrapping_sub(__av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int()); __av_mem[crate::ix::U((__ix1539) as usize)].set_int(__v1540); }
                        } else {
                            { let __ix1541 = (self.temp_ptr).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1541) as usize)].set_int(0i32); }
                        }
                        p = null;
                    }
                }
                whatsit_node | mark_node | ins_node => {
                    // §1146
                    {
                        if ((__av_mem[crate::ix::U((p) as usize)].hh_b0() == whatsit_node) && ((__av_mem[crate::ix::U((p) as usize)].hh_b1() == pdf_snapy_node) || (__av_mem[crate::ix::U((p) as usize)].hh_b1() == pdf_snapy_comp_node))) {
                            {
                                self.print(1386i32);
                                q = p;
                                p = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                                __av_mem[crate::ix::U((q) as usize)].set_hh_rh(null);
                                __av_mem[crate::ix::U((prev_p) as usize)].set_hh_rh(p);
                                if s {
                                    {
                                        if ((*self.disc_ptr.at::<3>(crate::ix::U(((vsplit_code) - 1) as usize))) == null) {
                                            self.disc_ptr[crate::ix::U(((vsplit_code) - 1) as usize)] = q;
                                        } else {
                                            __av_mem[crate::ix::U((r) as usize)].set_hh_rh(q);
                                        }
                                        r = q;
                                    }
                                } else {
                                    self.flush_node_list(q);
                                }
                            }
                        } else {
                            {
                                prev_p = p;
                                p = __av_mem[crate::ix::U((prev_p) as usize)].hh_rh();
                            }
                        }
                    }
                }
                glue_node | kern_node | penalty_node => {
                    {
                        q = p;
                        p = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                        __av_mem[crate::ix::U((q) as usize)].set_hh_rh(null);
                        __av_mem[crate::ix::U((prev_p) as usize)].set_hh_rh(p);
                        if s {
                            {
                                if ((*self.disc_ptr.at::<3>(crate::ix::U(((vsplit_code) - 1) as usize))) == null) {
                                    self.disc_ptr[crate::ix::U(((vsplit_code) - 1) as usize)] = q;
                                } else {
                                    __av_mem[crate::ix::U((r) as usize)].set_hh_rh(q);
                                }
                                r = q;
                            }
                        } else {
                            self.flush_node_list(q);
                        }
                    }
                }
                _ => {
                    self.confusion(1388i32);
                }
            }
        }
        prune_page_top = __av_mem[crate::ix::U((temp_head) as usize)].hh_rh();
        prune_page_top
    }

    /// The next subroutine finds the best place to break a given vertical list
    /// so as to obtain a box of height~`h`, with maximum depth~`d`.
    /// A pointer to the beginning of the vertical list is given,
    /// and a pointer to the optimum breakpoint is returned. The list is effectively
    /// followed by a forced break, i.e., a penalty node with the `eject_penalty`;
    /// if the best break occurs at this artificial node, the value `null` is returned.
    /// An array of six `scaled` distances is used to keep track of the height
    /// from the beginning of the list to the current place, just as in `line_break`.
    /// In fact, we use one of the same arrays, only changing its name to reflect
    /// its new significance.
    // §1148
    pub fn vert_break(&mut self, mut p: halfword, mut h: scaled, mut d: scaled) -> halfword {
        let mut vert_break: halfword = 0;
        let mut prev_p: halfword = 0; // §1148
        let mut q: halfword = 0; // §1148
        let mut r: halfword = 0; // §1148
        let mut pi: i32 = 0; // §1148
        let mut b: i32 = 0; // §1148
        let mut least_cost: i32 = 0; // §1148
        let mut best_place: halfword = 0; // §1148
        let mut prev_dp: scaled = 0; // §1148
        let mut t: small_number = 0; // §1148
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_done_f: {
            prev_p = p;
            least_cost = awful_bad;
            self.active_width[crate::ix::U(((1i32) - 1) as usize)] = 0i32;
            self.active_width[crate::ix::U(((2i32) - 1) as usize)] = 0i32;
            self.active_width[crate::ix::U(((3i32) - 1) as usize)] = 0i32;
            self.active_width[crate::ix::U(((4i32) - 1) as usize)] = 0i32;
            self.active_width[crate::ix::U(((5i32) - 1) as usize)] = 0i32;
            self.active_width[crate::ix::U(((6i32) - 1) as usize)] = 0i32;
            prev_dp = 0i32;
            while true {
                {
                    'l_not_found_f: {
                        'l_L90_f: {
                            // §1150
                            if (p == null) {
                                pi = (10000i32).wrapping_neg();
                            } else {
                                // §1151
                                match __av_mem[crate::ix::U((p) as usize)].hh_b0() {
                                    hlist_node | vlist_node | rule_node => {
                                        {
                                            { let __v1542 = (((*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(prev_dp)).wrapping_add(__av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1542; }
                                            prev_dp = __av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].int();
                                            break 'l_not_found_f;
                                        }
                                    }
                                    whatsit_node => {
                                        // §1613
                                        {
                                            if ((__av_mem[crate::ix::U((p) as usize)].hh_b1() == pdf_refxform_node) || (__av_mem[crate::ix::U((p) as usize)].hh_b1() == pdf_refximage_node)) {
                                                {
                                                    { let __v1543 = (((*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(prev_dp)).wrapping_add(__av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1543; }
                                                    prev_dp = __av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int();
                                                }
                                            }
                                            break 'l_not_found_f;
                                        }
                                    }
                                    glue_node => {
                                        // §1151
                                        if (__av_mem[crate::ix::U((prev_p) as usize)].hh_b0() < math_node) {
                                            pi = 0i32;
                                        } else {
                                            break 'l_L90_f;
                                        }
                                    }
                                    kern_node => {
                                        {
                                            if (__av_mem[crate::ix::U((p) as usize)].hh_rh() == null) {
                                                t = penalty_node;
                                            } else {
                                                t = __av_mem[crate::ix::U((__av_mem[crate::ix::U((p) as usize)].hh_rh()) as usize)].hh_b0();
                                            }
                                            if (t == glue_node) {
                                                pi = 0i32;
                                            } else {
                                                break 'l_L90_f;
                                            }
                                        }
                                    }
                                    penalty_node => {
                                        pi = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].int();
                                    }
                                    mark_node | ins_node => {
                                        break 'l_not_found_f;
                                    }
                                    _ => {
                                        self.confusion(1389i32);
                                    }
                                }
                            }
                            // §1152
                            if (pi < inf_penalty) {
                                {
                                    // §1153
                                    if ((*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize))) < h) {
                                        if ((((*self.active_width.at::<8>(crate::ix::U(((3i32) - 1) as usize))) != 0i32) || ((*self.active_width.at::<8>(crate::ix::U(((4i32) - 1) as usize))) != 0i32)) || ((*self.active_width.at::<8>(crate::ix::U(((5i32) - 1) as usize))) != 0i32)) {
                                            b = 0i32;
                                        } else {
                                            b = self.badness((h).wrapping_sub((*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))), (*self.active_width.at::<8>(crate::ix::U(((2i32) - 1) as usize))));
                                        }
                                    } else {
                                        if (((*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_sub(h) > (*self.active_width.at::<8>(crate::ix::U(((6i32) - 1) as usize)))) {
                                            b = awful_bad;
                                        } else {
                                            b = self.badness(((*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_sub(h), (*self.active_width.at::<8>(crate::ix::U(((6i32) - 1) as usize))));
                                        }
                                    }
                                    // §1152
                                    if (b < awful_bad) {
                                        if (pi <= (10000i32).wrapping_neg()) {
                                            b = pi;
                                        } else {
                                            if (b < inf_bad) {
                                                b = (b).wrapping_add(pi);
                                            } else {
                                                b = deplorable;
                                            }
                                        }
                                    }
                                    if (b <= least_cost) {
                                        {
                                            best_place = p;
                                            least_cost = b;
                                            self.best_height_plus_depth = ((*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(prev_dp);
                                        }
                                    }
                                    if ((b == awful_bad) || (pi <= (10000i32).wrapping_neg())) {
                                        break 'l_done_f;
                                    }
                                }
                            }
                            // §1150
                            if ((__av_mem[crate::ix::U((p) as usize)].hh_b0() < glue_node) || (__av_mem[crate::ix::U((p) as usize)].hh_b0() > kern_node)) {
                                break 'l_not_found_f;
                            }
                        }
                        if (__av_mem[crate::ix::U((p) as usize)].hh_b0() == kern_node) {
                            // §1154
                            q = p;
                        } else {
                            {
                                q = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_lh();
                                { let __ix1544 = (2i32).wrapping_add(__av_mem[crate::ix::U((q) as usize)].hh_b0()); let __v1545 = ((*self.active_width.at::<8>(crate::ix::U((((2i32).wrapping_add(__av_mem[crate::ix::U((q) as usize)].hh_b0())) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].int()); self.active_width[crate::ix::U(((__ix1544) - 1) as usize)] = __v1545; }
                                { let __v1546 = ((*self.active_width.at::<8>(crate::ix::U(((6i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int()); self.active_width[crate::ix::U(((6i32) - 1) as usize)] = __v1546; }
                                if ((__av_mem[crate::ix::U((q) as usize)].hh_b1() != normal) && (__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int() != 0i32)) {
                                    {
                                        if self.is_bit_set(__av_eqtb[crate::ix::U(((29388i32) - 1) as usize)].int(), 1i32) {
                                            {
                                                self.old_selector_ignored_err = self.selector;
                                                self.selector = log_only;
                                                {
                                                    crate::system::wr_ln(&mut self.log_file);
                                                }
                                                {
                                                    crate::system::wr_str(&mut self.log_file, "ignored: ");
                                                }
                                                self.print(1390i32);
                                                self.selector = self.old_selector_ignored_err;
                                            }
                                        } else {
                                            {
                                                {
                                                    self.dg_mark();
                                                    if (self.interaction == error_stop_mode) {
                                                    }
                                                    if self.file_line_error_style_p {
                                                        self.print_file_line();
                                                    } else {
                                                        self.print_nl(264i32);
                                                    }
                                                    self.print(1390i32);
                                                }
                                                {
                                                    self.help_ptr = 4i32;
                                                    self.help_line[crate::ix::U((3i32) as usize)] = 1391i32;
                                                    self.help_line[crate::ix::U((2i32) as usize)] = 1392i32;
                                                    self.help_line[crate::ix::U((1i32) as usize)] = 1393i32;
                                                    self.help_line[crate::ix::U((0i32) as usize)] = 1345i32;
                                                }
                                                self.error();
                                            }
                                        }
                                        r = self.new_spec(q);
                                        __av_mem[crate::ix::U((r) as usize)].set_hh_b1(normal);
                                        self.delete_glue_ref(q);
                                        __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_hh_lh(r);
                                        q = r;
                                    }
                                }
                            }
                        }
                        { let __v1547 = (((*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(prev_dp)).wrapping_add(__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1547; }
                        prev_dp = 0i32;
                    }
                    // §1150
                    if (prev_dp > d) {
                        {
                            { let __v1548 = (((*self.active_width.at::<8>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(prev_dp)).wrapping_sub(d); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1548; }
                            prev_dp = d;
                        }
                    }
                    // §1148
                    prev_p = p;
                    p = __av_mem[crate::ix::U((prev_p) as usize)].hh_rh();
                }
            }
        }
        vert_break = best_place;
        vert_break
    }

    /// The current marks for all mark classes are maintained by the `vsplit`
    /// and `fire_up` routines and are finally destroyed (for \.{INITEX} only)
    /// by the `final_cleanup` routine.  Apart from updating the current marks
    /// when mark nodes are encountered, these routines perform certain actions
    /// on all existing mark classes.  The recursive `do_marks` procedure walks
    /// through the whole tree or a subtree of existing mark class nodes and
    /// preforms certain actions indicted by its first parameter `a`, the action
    /// code.  The second parameter `l` indicates the level of recursion (at
    /// most four); the third parameter points to a nonempty tree or subtree.
    /// The result is `true` if the complete tree or subtree has been deleted.
    // §1826
    pub fn do_marks(&mut self, mut a: small_number, mut l: small_number, mut q: halfword) -> bool {
        let mut do_marks: bool = false;
        let mut i: small_number = 0; // §1826
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if (l < 4i32) {
            {
                {
                    let __for_end_4 = 15i32;
                    i = 0i32;
                    while i <= __for_end_4 {
                        {
                            if (((i) % 2) != 0) {
                                self.cur_ptr = __av_mem[crate::ix::U((((q).wrapping_add((i / 2i32))).wrapping_add(1i32)) as usize)].hh_rh();
                            } else {
                                self.cur_ptr = __av_mem[crate::ix::U((((q).wrapping_add((i / 2i32))).wrapping_add(1i32)) as usize)].hh_lh();
                            }
                            if (self.cur_ptr != null) {
                                if self.do_marks(a, (l).wrapping_add(1i32), self.cur_ptr) {
                                    {
                                        if (((i) % 2) != 0) {
                                            __av_mem[crate::ix::U((((q).wrapping_add((i / 2i32))).wrapping_add(1i32)) as usize)].set_hh_rh(null);
                                        } else {
                                            __av_mem[crate::ix::U((((q).wrapping_add((i / 2i32))).wrapping_add(1i32)) as usize)].set_hh_lh(null);
                                        }
                                        { let __v1549 = (__av_mem[crate::ix::U((q) as usize)].hh_b1()).wrapping_sub(1i32); __av_mem[crate::ix::U((q) as usize)].set_hh_b1(__v1549); }
                                    }
                                }
                            }
                        }
                        i = i.wrapping_add(1);
                    }
                }
                if (__av_mem[crate::ix::U((q) as usize)].hh_b1() == 0i32) {
                    {
                        self.free_node(q, index_node_size);
                        q = null;
                    }
                }
            }
        } else {
            {
                match a {
                    vsplit_init => {
                        // §1827
                        if (__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_rh() != null) {
                            {
                                self.delete_token_ref(__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_rh());
                                __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].set_hh_rh(null);
                                self.delete_token_ref(__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].hh_lh());
                                __av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].set_hh_lh(null);
                            }
                        }
                    }
                    fire_up_init => {
                        // §1829
                        if (__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_lh() != null) {
                            {
                                if (__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_lh() != null) {
                                    self.delete_token_ref(__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_lh());
                                }
                                self.delete_token_ref(__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_rh());
                                __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_rh(null);
                                if (__av_mem[crate::ix::U((__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_lh()) as usize)].hh_rh() == null) {
                                    {
                                        self.delete_token_ref(__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_lh());
                                        __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].set_hh_lh(null);
                                    }
                                } else {
                                    { let __ix1550 = __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_lh(); let __v1551 = (__av_mem[crate::ix::U((__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_lh()) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1550) as usize)].set_hh_lh(__v1551); }
                                }
                                { let __v1552 = __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_lh(); __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_lh(__v1552); }
                            }
                        }
                    }
                    fire_up_done => {
                        // §1830
                        if ((__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_lh() != null) && (__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_rh() == null)) {
                            {
                                { let __v1553 = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_lh(); __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_rh(__v1553); }
                                { let __ix1554 = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_lh(); let __v1555 = (__av_mem[crate::ix::U((__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_lh()) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1554) as usize)].set_hh_lh(__v1555); }
                            }
                        }
                    }
                    destroy_marks => {
                        // §1832
                        {
                            let __for_end_6 = split_bot_mark_code;
                            i = top_mark_code;
                            while i <= __for_end_6 {
                                {
                                    if (((i) % 2) != 0) {
                                        self.cur_ptr = __av_mem[crate::ix::U((((q).wrapping_add((i / 2i32))).wrapping_add(1i32)) as usize)].hh_rh();
                                    } else {
                                        self.cur_ptr = __av_mem[crate::ix::U((((q).wrapping_add((i / 2i32))).wrapping_add(1i32)) as usize)].hh_lh();
                                    }
                                    if (self.cur_ptr != null) {
                                        {
                                            self.delete_token_ref(self.cur_ptr);
                                            if (((i) % 2) != 0) {
                                                __av_mem[crate::ix::U((((q).wrapping_add((i / 2i32))).wrapping_add(1i32)) as usize)].set_hh_rh(null);
                                            } else {
                                                __av_mem[crate::ix::U((((q).wrapping_add((i / 2i32))).wrapping_add(1i32)) as usize)].set_hh_lh(null);
                                            }
                                        }
                                    }
                                }
                                i = i.wrapping_add(1);
                            }
                        }
                    }
                    _ => {}
                }
                // §1826
                if (__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_lh() == null) {
                    if (__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].hh_lh() == null) {
                        {
                            self.free_node(q, mark_class_node_size);
                            q = null;
                        }
                    }
                }
            }
        }
        do_marks = (q == null);
        do_marks
    }

    /// Now we are ready to consider `vsplit` itself. Most of
    /// its work is accomplished by the two subroutines that we have just considered.
    /// Given the number of a vlist box `n`, and given a desired page height `h`,
    /// the `vsplit` function finds the best initial segment of the vlist and
    /// returns a box for a page of height~`h`. The remainder of the vlist, if
    /// any, replaces the original box, after removing glue and penalties and
    /// adjusting for `split_top_skip`. Mark nodes in the split-off box are used to
    /// set the values of `split_first_mark` and `split_bot_mark`; we use the
    /// fact that `split_first_mark=null` if and only if `split_bot_mark=null`.
    /// The original box becomes ``void'' if and only if it has been entirely
    /// extracted.  The extracted box is ``void'' if and only if the original
    /// box was void (or if it was, erroneously, an hlist box).
    // §1155
    pub fn vsplit(&mut self, mut n: halfword, mut h: scaled) -> halfword {
        let mut vsplit: halfword = 0;
        let mut v: halfword = 0; // §1155
        let mut p: halfword = 0; // §1155
        let mut q: halfword = 0; // §1155
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            'l_done_f: {
                self.cur_val = n;
                {
                    if self.bm_rec_on {
                        self.flashtex_bm_box(self.cur_val);
                    }
                    if (self.cur_val < 256i32) {
                        v = __av_eqtb[crate::ix::U((((box_base).wrapping_add(self.cur_val)) - 1) as usize)].hh_rh();
                    } else {
                        {
                            self.find_sa_element(box_val, self.cur_val, false);
                            if (self.cur_ptr == null) {
                                v = null;
                            } else {
                                v = __av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(1i32)) as usize)].hh_rh();
                            }
                        }
                    }
                }
                self.flush_node_list((*self.disc_ptr.at::<3>(crate::ix::U(((vsplit_code) - 1) as usize))));
                self.disc_ptr[crate::ix::U(((vsplit_code) - 1) as usize)] = null;
                if ((*self.sa_root.at::<7>(crate::ix::U((mark_val) as usize))) != null) {
                    if self.do_marks(vsplit_init, 0i32, (*self.sa_root.at::<7>(crate::ix::U((mark_val) as usize)))) {
                        self.sa_root[crate::ix::U((mark_val) as usize)] = null;
                    }
                }
                if ((*self.cur_mark.at::<5>(crate::ix::U((split_first_mark_code) as usize))) != null) {
                    {
                        self.delete_token_ref((*self.cur_mark.at::<5>(crate::ix::U((split_first_mark_code) as usize))));
                        self.cur_mark[crate::ix::U((split_first_mark_code) as usize)] = null;
                        self.delete_token_ref((*self.cur_mark.at::<5>(crate::ix::U((split_bot_mark_code) as usize))));
                        self.cur_mark[crate::ix::U((split_bot_mark_code) as usize)] = null;
                    }
                }
                // §1156
                if (v == null) {
                    {
                        vsplit = null;
                        break 'l_exit_f;
                    }
                }
                if (__av_mem[crate::ix::U((v) as usize)].hh_b0() != vlist_node) {
                    {
                        {
                            self.dg_mark();
                            if (self.interaction == error_stop_mode) {
                            }
                            if self.file_line_error_style_p {
                                self.print_file_line();
                            } else {
                                self.print_nl(264i32);
                            }
                            self.print(345i32);
                        }
                        self.print_esc(1394i32);
                        self.print(1395i32);
                        self.print_esc(1396i32);
                        {
                            self.help_ptr = 2i32;
                            self.help_line[crate::ix::U((1i32) as usize)] = 1397i32;
                            self.help_line[crate::ix::U((0i32) as usize)] = 1398i32;
                        }
                        self.error();
                        vsplit = null;
                        break 'l_exit_f;
                    }
                }
                // §1155
                q = self.vert_break(__av_mem[crate::ix::U(((v).wrapping_add(5i32)) as usize)].hh_rh(), h, __av_eqtb[crate::ix::U(((29909i32) - 1) as usize)].int());
                // §1157
                p = __av_mem[crate::ix::U(((v).wrapping_add(5i32)) as usize)].hh_rh();
                if (p == q) {
                    __av_mem[crate::ix::U(((v).wrapping_add(5i32)) as usize)].set_hh_rh(null);
                } else {
                    while true {
                        {
                            if (__av_mem[crate::ix::U((p) as usize)].hh_b0() == mark_node) {
                                if (__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_lh() != 0i32) {
                                    // §1828
                                    {
                                        self.find_sa_element(mark_val, __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_lh(), true);
                                        if (__av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(2i32)) as usize)].hh_rh() == null) {
                                            {
                                                { let __ix1556 = (self.cur_ptr).wrapping_add(2i32); let __v1557 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1556) as usize)].set_hh_rh(__v1557); }
                                                { let __ix1558 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); let __v1559 = (__av_mem[crate::ix::U((__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh()) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1558) as usize)].set_hh_lh(__v1559); }
                                            }
                                        } else {
                                            self.delete_token_ref(__av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(3i32)) as usize)].hh_lh());
                                        }
                                        { let __ix1560 = (self.cur_ptr).wrapping_add(3i32); let __v1561 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1560) as usize)].set_hh_lh(__v1561); }
                                        { let __ix1562 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); let __v1563 = (__av_mem[crate::ix::U((__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh()) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1562) as usize)].set_hh_lh(__v1563); }
                                    }
                                } else {
                                    // §1157
                                    if ((*self.cur_mark.at::<5>(crate::ix::U((split_first_mark_code) as usize))) == null) {
                                        {
                                            { let __v1564 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); self.cur_mark[crate::ix::U((split_first_mark_code) as usize)] = __v1564; }
                                            { let __v1565 = (*self.cur_mark.at::<5>(crate::ix::U((split_first_mark_code) as usize))); self.cur_mark[crate::ix::U((split_bot_mark_code) as usize)] = __v1565; }
                                            { let __ix1566 = (*self.cur_mark.at::<5>(crate::ix::U((split_first_mark_code) as usize))); let __v1567 = (__av_mem[crate::ix::U(((*self.cur_mark.at::<5>(crate::ix::U((split_first_mark_code) as usize)))) as usize)].hh_lh()).wrapping_add(2i32); __av_mem[crate::ix::U((__ix1566) as usize)].set_hh_lh(__v1567); }
                                        }
                                    } else {
                                        {
                                            self.delete_token_ref((*self.cur_mark.at::<5>(crate::ix::U((split_bot_mark_code) as usize))));
                                            { let __v1568 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); self.cur_mark[crate::ix::U((split_bot_mark_code) as usize)] = __v1568; }
                                            { let __ix1569 = (*self.cur_mark.at::<5>(crate::ix::U((split_bot_mark_code) as usize))); let __v1570 = (__av_mem[crate::ix::U(((*self.cur_mark.at::<5>(crate::ix::U((split_bot_mark_code) as usize)))) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1569) as usize)].set_hh_lh(__v1570); }
                                        }
                                    }
                                }
                            }
                            if (__av_mem[crate::ix::U((p) as usize)].hh_rh() == q) {
                                {
                                    __av_mem[crate::ix::U((p) as usize)].set_hh_rh(null);
                                    break 'l_done_f;
                                }
                            }
                            p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                        }
                    }
                }
            }
            // §1155
            q = self.prune_page_top(q, (__av_eqtb[crate::ix::U(((29386i32) - 1) as usize)].int() > 0i32));
            p = __av_mem[crate::ix::U(((v).wrapping_add(5i32)) as usize)].hh_rh();
            self.free_node(v, box_node_size);
            if (q != null) {
                q = self.vpackage(q, 0i32, additional, max_dimen);
            }
            if (self.cur_val < 256i32) {
                { let __ix1571 = (box_base).wrapping_add(self.cur_val); __av_eqtb[crate::ix::U(((__ix1571) - 1) as usize)].set_hh_rh(q); }
            } else {
                {
                    self.find_sa_element(box_val, self.cur_val, false);
                    if (self.cur_ptr != null) {
                        {
                            { let __ix1572 = (self.cur_ptr).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1572) as usize)].set_hh_rh(q); }
                            { let __ix1573 = (self.cur_ptr).wrapping_add(1i32); let __v1574 = (__av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(1i32)) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1573) as usize)].set_hh_lh(__v1574); }
                            self.delete_sa_ref(self.cur_ptr);
                        }
                    }
                }
            }
            vsplit = self.vpackage(p, h, exactly, __av_eqtb[crate::ix::U(((29909i32) - 1) as usize)].int());
        }
        vsplit
    }

    // §1163
    pub fn print_totals(&mut self) {
        self.print_scaled((*self.page_so_far.at::<8>(crate::ix::U((1i32) as usize))));
        if ((*self.page_so_far.at::<8>(crate::ix::U((2i32) as usize))) != 0i32) {
            {
                self.print(317i32);
                self.print_scaled((*self.page_so_far.at::<8>(crate::ix::U((2i32) as usize))));
                self.print(345i32);
            }
        }
        if ((*self.page_so_far.at::<8>(crate::ix::U((3i32) as usize))) != 0i32) {
            {
                self.print(317i32);
                self.print_scaled((*self.page_so_far.at::<8>(crate::ix::U((3i32) as usize))));
                self.print(316i32);
            }
        }
        if ((*self.page_so_far.at::<8>(crate::ix::U((4i32) as usize))) != 0i32) {
            {
                self.print(317i32);
                self.print_scaled((*self.page_so_far.at::<8>(crate::ix::U((4i32) as usize))));
                self.print(1407i32);
            }
        }
        if ((*self.page_so_far.at::<8>(crate::ix::U((5i32) as usize))) != 0i32) {
            {
                self.print(317i32);
                self.print_scaled((*self.page_so_far.at::<8>(crate::ix::U((5i32) as usize))));
                self.print(1408i32);
            }
        }
        if ((*self.page_so_far.at::<8>(crate::ix::U((6i32) as usize))) != 0i32) {
            {
                self.print(318i32);
                self.print_scaled((*self.page_so_far.at::<8>(crate::ix::U((6i32) as usize))));
            }
        }
    }

    /// Here is a procedure that is called when the `page_contents` is changing
    /// from `empty` to `inserts_only` or `box_there`.
    // §1165
    pub fn freeze_page_specs(&mut self, mut s: small_number) {
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        self.page_contents = s;
        { let __v1575 = __av_eqtb[crate::ix::U(((29907i32) - 1) as usize)].int(); self.page_so_far[crate::ix::U((0i32) as usize)] = __v1575; }
        self.page_max_depth = __av_eqtb[crate::ix::U(((29908i32) - 1) as usize)].int();
        self.page_so_far[crate::ix::U((7i32) as usize)] = 0i32;
        self.page_so_far[crate::ix::U((1i32) as usize)] = 0i32;
        self.page_so_far[crate::ix::U((2i32) as usize)] = 0i32;
        self.page_so_far[crate::ix::U((3i32) as usize)] = 0i32;
        self.page_so_far[crate::ix::U((4i32) as usize)] = 0i32;
        self.page_so_far[crate::ix::U((5i32) as usize)] = 0i32;
        self.page_so_far[crate::ix::U((6i32) as usize)] = 0i32;
        self.least_page_cost = awful_bad;
        if (__av_eqtb[crate::ix::U(((29310i32) - 1) as usize)].int() > 0i32) {
            {
                self.begin_diagnostic();
                self.print_nl(1416i32);
                self.print_scaled((*self.page_so_far.at::<8>(crate::ix::U((0i32) as usize))));
                self.print(1417i32);
                self.print_scaled(self.page_max_depth);
                self.end_diagnostic(false);
            }
        }
    }

    /// At certain times box 255 is supposed to be void (i.e., `null`),
    /// or an insertion box is supposed to be ready to accept a vertical list.
    /// If not, an error message is printed, and the following subroutine
    /// flushes the unwanted contents, reporting them to the user.
    // §1170
    pub fn box_error(&mut self, mut n: eight_bits) {
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        self.error();
        self.begin_diagnostic();
        self.print_nl(1010i32);
        self.show_box(__av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].hh_rh());
        self.end_diagnostic(true);
        self.flush_node_list(__av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].hh_rh());
        __av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].set_hh_rh(null);
    }

    /// The following procedure guarantees that a given box register
    /// does not contain an \.{\\hbox}.
    // §1171
    pub fn ensure_vbox(&mut self, mut n: eight_bits) {
        let mut p: halfword = 0; // §1171
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        p = __av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].hh_rh();
        if (p != null) {
            if (__av_mem[crate::ix::U((p) as usize)].hh_b0() == hlist_node) {
                {
                    {
                        self.dg_mark();
                        if (self.interaction == error_stop_mode) {
                        }
                        if self.file_line_error_style_p {
                            self.print_file_line();
                        } else {
                            self.print_nl(264i32);
                        }
                        self.print(1418i32);
                    }
                    {
                        self.help_ptr = 3i32;
                        self.help_line[crate::ix::U((2i32) as usize)] = 1419i32;
                        self.help_line[crate::ix::U((1i32) as usize)] = 1420i32;
                        self.help_line[crate::ix::U((0i32) as usize)] = 1421i32;
                    }
                    self.box_error(n);
                }
            }
        }
    }

    /// When the page builder has looked at as much material as could appear before
    /// the next page break, it makes its decision. The break that gave minimum
    /// badness will be used to put a completed ``page'' into box 255, with insertions
    /// appended to their other boxes.
    /// We also set the values of `top_mark`, `first_mark`, and `bot_mark`. The
    /// program uses the fact that `bot_mark<>null` implies `first_mark<>null`;
    /// it also knows that `bot_mark=null` implies `top_mark=first_mark=null`.
    /// The `fire_up` subroutine prepares to output the current page at the best
    /// place; then it fires up the user's output routine, if there is one,
    /// or it simply ships out the page. There is one parameter, `c`, which represents
    /// the node that was being contributed to the page when the decision to
    /// force an output was made.
    /// @<Declare the procedure called `fire_up`
    // §1190
    pub fn fire_up(&mut self, mut c: halfword) {
        let mut p: halfword = 0; // §1190
        let mut q: halfword = 0; // §1190
        let mut r: halfword = 0; // §1190
        let mut s: halfword = 0; // §1190
        let mut prev_p: halfword = 0; // §1190
        let mut n: i32 = 0; // §1190
        let mut wait: bool = false; // §1190
        let mut save_vbadness: i32 = 0; // §1190
        let mut save_vfuzz: scaled = 0; // §1190
        let mut save_split_top_skip: halfword = 0; // §1190
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            // §1191
            if (__av_mem[crate::ix::U((self.best_page_break) as usize)].hh_b0() == penalty_node) {
                {
                    self.geq_word_define(29316i32, __av_mem[crate::ix::U(((self.best_page_break).wrapping_add(1i32)) as usize)].int());
                    { let __ix1576 = (self.best_page_break).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1576) as usize)].set_int(inf_penalty); }
                }
            } else {
                self.geq_word_define(29316i32, inf_penalty);
            }
            // §1190
            if ((*self.sa_root.at::<7>(crate::ix::U((mark_val) as usize))) != null) {
                if self.do_marks(fire_up_init, 0i32, (*self.sa_root.at::<7>(crate::ix::U((mark_val) as usize)))) {
                    self.sa_root[crate::ix::U((mark_val) as usize)] = null;
                }
            }
            if ((*self.cur_mark.at::<5>(crate::ix::U((bot_mark_code) as usize))) != null) {
                {
                    if ((*self.cur_mark.at::<5>(crate::ix::U((top_mark_code) as usize))) != null) {
                        self.delete_token_ref((*self.cur_mark.at::<5>(crate::ix::U((top_mark_code) as usize))));
                    }
                    { let __v1577 = (*self.cur_mark.at::<5>(crate::ix::U((bot_mark_code) as usize))); self.cur_mark[crate::ix::U((top_mark_code) as usize)] = __v1577; }
                    { let __ix1578 = (*self.cur_mark.at::<5>(crate::ix::U((top_mark_code) as usize))); let __v1579 = (__av_mem[crate::ix::U(((*self.cur_mark.at::<5>(crate::ix::U((top_mark_code) as usize)))) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1578) as usize)].set_hh_lh(__v1579); }
                    self.delete_token_ref((*self.cur_mark.at::<5>(crate::ix::U((first_mark_code) as usize))));
                    self.cur_mark[crate::ix::U((first_mark_code) as usize)] = null;
                }
            }
            // §1192
            if (c == self.best_page_break) {
                self.best_page_break = null;
            }
            // §1193
            if (__av_eqtb[crate::ix::U(((27688i32) - 1) as usize)].hh_rh() != null) {
                {
                    {
                        self.dg_mark();
                        if (self.interaction == error_stop_mode) {
                        }
                        if self.file_line_error_style_p {
                            self.print_file_line();
                        } else {
                            self.print_nl(264i32);
                        }
                        self.print(345i32);
                    }
                    self.print_esc(430i32);
                    self.print(1431i32);
                    {
                        self.help_ptr = 2i32;
                        self.help_line[crate::ix::U((1i32) as usize)] = 1432i32;
                        self.help_line[crate::ix::U((0i32) as usize)] = 1421i32;
                    }
                    self.box_error(255i32);
                }
            }
            // §1192
            self.insert_penalties = 0i32;
            save_split_top_skip = __av_eqtb[crate::ix::U(((26638i32) - 1) as usize)].hh_rh();
            if (__av_eqtb[crate::ix::U(((29330i32) - 1) as usize)].int() <= 0i32) {
                // §1196
                {
                    r = __av_mem[crate::ix::U((page_ins_head) as usize)].hh_rh();
                    while (r != page_ins_head) {
                        {
                            if (__av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].hh_lh() != null) {
                                {
                                    n = __av_mem[crate::ix::U((r) as usize)].hh_b1();
                                    self.ensure_vbox(n);
                                    if (__av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].hh_rh() == null) {
                                        { let __v1580 = self.new_null_box(); __av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].set_hh_rh(__v1580); }
                                    }
                                    p = (__av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].hh_rh()).wrapping_add(5i32);
                                    while (__av_mem[crate::ix::U((p) as usize)].hh_rh() != null) {
                                        p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                                    }
                                    __av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].set_hh_rh(p);
                                }
                            }
                            r = __av_mem[crate::ix::U((r) as usize)].hh_rh();
                        }
                    }
                }
            }
            // §1192
            q = hold_head;
            __av_mem[crate::ix::U((q) as usize)].set_hh_rh(null);
            prev_p = page_head;
            p = __av_mem[crate::ix::U((prev_p) as usize)].hh_rh();
            while (p != self.best_page_break) {
                {
                    if (__av_mem[crate::ix::U((p) as usize)].hh_b0() == ins_node) {
                        {
                            if (__av_eqtb[crate::ix::U(((29330i32) - 1) as usize)].int() <= 0i32) {
                                // §1198
                                {
                                    r = __av_mem[crate::ix::U((page_ins_head) as usize)].hh_rh();
                                    while (__av_mem[crate::ix::U((r) as usize)].hh_b1() != __av_mem[crate::ix::U((p) as usize)].hh_b1()) {
                                        r = __av_mem[crate::ix::U((r) as usize)].hh_rh();
                                    }
                                    if (__av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].hh_lh() == null) {
                                        wait = true;
                                    } else {
                                        {
                                            wait = false;
                                            s = __av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].hh_rh();
                                            { let __v1581 = __av_mem[crate::ix::U(((p).wrapping_add(4i32)) as usize)].hh_lh(); __av_mem[crate::ix::U((s) as usize)].set_hh_rh(__v1581); }
                                            if (__av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].hh_lh() == p) {
                                                // §1199
                                                {
                                                    if (__av_mem[crate::ix::U((r) as usize)].hh_b0() == split_up) {
                                                        if ((__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].hh_lh() == p) && (__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].hh_rh() != null)) {
                                                            {
                                                                while (__av_mem[crate::ix::U((s) as usize)].hh_rh() != __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].hh_rh()) {
                                                                    s = __av_mem[crate::ix::U((s) as usize)].hh_rh();
                                                                }
                                                                __av_mem[crate::ix::U((s) as usize)].set_hh_rh(null);
                                                                { let __v1582 = __av_mem[crate::ix::U(((p).wrapping_add(4i32)) as usize)].hh_rh(); __av_eqtb[crate::ix::U(((26638i32) - 1) as usize)].set_hh_rh(__v1582); }
                                                                { let __v1583 = self.prune_page_top(__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].hh_rh(), false); __av_mem[crate::ix::U(((p).wrapping_add(4i32)) as usize)].set_hh_lh(__v1583); }
                                                                if (__av_mem[crate::ix::U(((p).wrapping_add(4i32)) as usize)].hh_lh() != null) {
                                                                    {
                                                                        self.temp_ptr = self.vpackage(__av_mem[crate::ix::U(((p).wrapping_add(4i32)) as usize)].hh_lh(), 0i32, additional, max_dimen);
                                                                        { let __v1584 = (__av_mem[crate::ix::U(((self.temp_ptr).wrapping_add(3i32)) as usize)].int()).wrapping_add(__av_mem[crate::ix::U(((self.temp_ptr).wrapping_add(2i32)) as usize)].int()); __av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].set_int(__v1584); }
                                                                        self.free_node(self.temp_ptr, box_node_size);
                                                                        wait = true;
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                    __av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].set_hh_lh(null);
                                                    n = __av_mem[crate::ix::U((r) as usize)].hh_b1();
                                                    self.temp_ptr = __av_mem[crate::ix::U(((__av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].hh_rh()).wrapping_add(5i32)) as usize)].hh_rh();
                                                    self.free_node(__av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].hh_rh(), box_node_size);
                                                    { let __v1585 = self.vpackage(self.temp_ptr, 0i32, additional, max_dimen); __av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].set_hh_rh(__v1585); }
                                                }
                                            } else {
                                                // §1198
                                                {
                                                    while (__av_mem[crate::ix::U((s) as usize)].hh_rh() != null) {
                                                        s = __av_mem[crate::ix::U((s) as usize)].hh_rh();
                                                    }
                                                    __av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].set_hh_rh(s);
                                                }
                                            }
                                        }
                                    }
                                    // §1200
                                    { let __v1586 = __av_mem[crate::ix::U((p) as usize)].hh_rh(); __av_mem[crate::ix::U((prev_p) as usize)].set_hh_rh(__v1586); }
                                    __av_mem[crate::ix::U((p) as usize)].set_hh_rh(null);
                                    if wait {
                                        {
                                            __av_mem[crate::ix::U((q) as usize)].set_hh_rh(p);
                                            q = p;
                                            self.insert_penalties = (self.insert_penalties).wrapping_add(1i32);
                                        }
                                    } else {
                                        {
                                            self.delete_glue_ref(__av_mem[crate::ix::U(((p).wrapping_add(4i32)) as usize)].hh_rh());
                                            self.free_node(p, ins_node_size);
                                        }
                                    }
                                    p = prev_p;
                                }
                            }
                        }
                    } else {
                        // §1192
                        if (__av_mem[crate::ix::U((p) as usize)].hh_b0() == mark_node) {
                            if (__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_lh() != 0i32) {
                                // §1831
                                {
                                    self.find_sa_element(mark_val, __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_lh(), true);
                                    if (__av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(1i32)) as usize)].hh_rh() == null) {
                                        {
                                            { let __ix1587 = (self.cur_ptr).wrapping_add(1i32); let __v1588 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1587) as usize)].set_hh_rh(__v1588); }
                                            { let __ix1589 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); let __v1590 = (__av_mem[crate::ix::U((__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh()) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1589) as usize)].set_hh_lh(__v1590); }
                                        }
                                    }
                                    if (__av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(2i32)) as usize)].hh_lh() != null) {
                                        self.delete_token_ref(__av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(2i32)) as usize)].hh_lh());
                                    }
                                    { let __ix1591 = (self.cur_ptr).wrapping_add(2i32); let __v1592 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1591) as usize)].set_hh_lh(__v1592); }
                                    { let __ix1593 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); let __v1594 = (__av_mem[crate::ix::U((__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh()) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1593) as usize)].set_hh_lh(__v1594); }
                                }
                            } else {
                                // §1194
                                {
                                    if ((*self.cur_mark.at::<5>(crate::ix::U((first_mark_code) as usize))) == null) {
                                        {
                                            { let __v1595 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); self.cur_mark[crate::ix::U((first_mark_code) as usize)] = __v1595; }
                                            { let __ix1596 = (*self.cur_mark.at::<5>(crate::ix::U((first_mark_code) as usize))); let __v1597 = (__av_mem[crate::ix::U(((*self.cur_mark.at::<5>(crate::ix::U((first_mark_code) as usize)))) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1596) as usize)].set_hh_lh(__v1597); }
                                        }
                                    }
                                    if ((*self.cur_mark.at::<5>(crate::ix::U((bot_mark_code) as usize))) != null) {
                                        self.delete_token_ref((*self.cur_mark.at::<5>(crate::ix::U((bot_mark_code) as usize))));
                                    }
                                    { let __v1598 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); self.cur_mark[crate::ix::U((bot_mark_code) as usize)] = __v1598; }
                                    { let __ix1599 = (*self.cur_mark.at::<5>(crate::ix::U((bot_mark_code) as usize))); let __v1600 = (__av_mem[crate::ix::U(((*self.cur_mark.at::<5>(crate::ix::U((bot_mark_code) as usize)))) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1599) as usize)].set_hh_lh(__v1600); }
                                }
                            }
                        }
                    }
                    // §1192
                    prev_p = p;
                    p = __av_mem[crate::ix::U((prev_p) as usize)].hh_rh();
                }
            }
            __av_eqtb[crate::ix::U(((26638i32) - 1) as usize)].set_hh_rh(save_split_top_skip);
            // §1195
            if (p != null) {
                {
                    if (__av_mem[crate::ix::U((contrib_head) as usize)].hh_rh() == null) {
                        if (self.nest_ptr == 0i32) {
                            self.cur_list.tail_field = self.page_tail;
                        } else {
                            self.nest[crate::ix::U((0i32) as usize)].tail_field = self.page_tail;
                        }
                    }
                    { let __ix1601 = self.page_tail; let __v1602 = __av_mem[crate::ix::U((contrib_head) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1601) as usize)].set_hh_rh(__v1602); }
                    __av_mem[crate::ix::U((contrib_head) as usize)].set_hh_rh(p);
                    __av_mem[crate::ix::U((prev_p) as usize)].set_hh_rh(null);
                }
            }
            save_vbadness = __av_eqtb[crate::ix::U(((29304i32) - 1) as usize)].int();
            __av_eqtb[crate::ix::U(((29304i32) - 1) as usize)].set_int(inf_bad);
            save_vfuzz = __av_eqtb[crate::ix::U(((29912i32) - 1) as usize)].int();
            __av_eqtb[crate::ix::U(((29912i32) - 1) as usize)].set_int(max_dimen);
            { let __v1603 = self.vpackage(__av_mem[crate::ix::U((page_head) as usize)].hh_rh(), self.best_size, exactly, self.page_max_depth); __av_eqtb[crate::ix::U(((27688i32) - 1) as usize)].set_hh_rh(__v1603); }
            __av_eqtb[crate::ix::U(((29304i32) - 1) as usize)].set_int(save_vbadness);
            __av_eqtb[crate::ix::U(((29912i32) - 1) as usize)].set_int(save_vfuzz);
            if (self.last_glue != max_halfword) {
                self.delete_glue_ref(self.last_glue);
            }
            // §1169
            self.page_contents = empty;
            self.page_tail = page_head;
            __av_mem[crate::ix::U((page_head) as usize)].set_hh_rh(null);
            self.last_glue = max_halfword;
            self.last_penalty = 0i32;
            self.last_kern = 0i32;
            self.last_node_type = (1i32).wrapping_neg();
            self.page_so_far[crate::ix::U((7i32) as usize)] = 0i32;
            self.page_max_depth = 0i32;
            // §1195
            if (q != hold_head) {
                {
                    { let __v1604 = __av_mem[crate::ix::U((hold_head) as usize)].hh_rh(); __av_mem[crate::ix::U((page_head) as usize)].set_hh_rh(__v1604); }
                    self.page_tail = q;
                }
            }
            // §1197
            r = __av_mem[crate::ix::U((page_ins_head) as usize)].hh_rh();
            while (r != page_ins_head) {
                {
                    q = __av_mem[crate::ix::U((r) as usize)].hh_rh();
                    self.free_node(r, page_ins_node_size);
                    r = q;
                }
            }
            __av_mem[crate::ix::U((page_ins_head) as usize)].set_hh_rh(page_ins_head);
            // §1190
            if ((*self.sa_root.at::<7>(crate::ix::U((mark_val) as usize))) != null) {
                if self.do_marks(fire_up_done, 0i32, (*self.sa_root.at::<7>(crate::ix::U((mark_val) as usize)))) {
                    self.sa_root[crate::ix::U((mark_val) as usize)] = null;
                }
            }
            if (((*self.cur_mark.at::<5>(crate::ix::U((top_mark_code) as usize))) != null) && ((*self.cur_mark.at::<5>(crate::ix::U((first_mark_code) as usize))) == null)) {
                {
                    { let __v1605 = (*self.cur_mark.at::<5>(crate::ix::U((top_mark_code) as usize))); self.cur_mark[crate::ix::U((first_mark_code) as usize)] = __v1605; }
                    { let __ix1606 = (*self.cur_mark.at::<5>(crate::ix::U((top_mark_code) as usize))); let __v1607 = (__av_mem[crate::ix::U(((*self.cur_mark.at::<5>(crate::ix::U((top_mark_code) as usize)))) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1606) as usize)].set_hh_lh(__v1607); }
                }
            }
            if (__av_eqtb[crate::ix::U(((output_routine_loc) - 1) as usize)].hh_rh() != null) {
                if (self.dead_cycles >= __av_eqtb[crate::ix::U(((29317i32) - 1) as usize)].int()) {
                    // §1202
                    {
                        {
                            self.dg_mark();
                            if (self.interaction == error_stop_mode) {
                            }
                            if self.file_line_error_style_p {
                                self.print_file_line();
                            } else {
                                self.print_nl(264i32);
                            }
                            self.print(1433i32);
                        }
                        self.print_int(((self.dead_cycles) as i64));
                        self.print(1434i32);
                        {
                            self.help_ptr = 3i32;
                            self.help_line[crate::ix::U((2i32) as usize)] = 1435i32;
                            self.help_line[crate::ix::U((1i32) as usize)] = 1436i32;
                            self.help_line[crate::ix::U((0i32) as usize)] = 1437i32;
                        }
                        self.error();
                    }
                } else {
                    // §1203
                    {
                        self.output_active = true;
                        self.dead_cycles = (self.dead_cycles).wrapping_add(1i32);
                        self.push_nest();
                        self.cur_list.mode_field = (1i32).wrapping_neg();
                        { let __v1608 = __av_eqtb[crate::ix::U(((29935i32) - 1) as usize)].int(); self.cur_list.aux_field.set_int(__v1608); }
                        self.cur_list.ml_field = (self.line).wrapping_neg();
                        self.begin_token_list(__av_eqtb[crate::ix::U(((output_routine_loc) - 1) as usize)].hh_rh(), output_text);
                        self.new_save_level(output_group);
                        self.normal_paragraph();
                        self.scan_left_brace();
                        break 'l_exit_f;
                    }
                }
            }
            // §1201
            {
                if (__av_mem[crate::ix::U((page_head) as usize)].hh_rh() != null) {
                    {
                        if (__av_mem[crate::ix::U((contrib_head) as usize)].hh_rh() == null) {
                            if (self.nest_ptr == 0i32) {
                                self.cur_list.tail_field = self.page_tail;
                            } else {
                                self.nest[crate::ix::U((0i32) as usize)].tail_field = self.page_tail;
                            }
                        } else {
                            { let __ix1609 = self.page_tail; let __v1610 = __av_mem[crate::ix::U((contrib_head) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1609) as usize)].set_hh_rh(__v1610); }
                        }
                        { let __v1611 = __av_mem[crate::ix::U((page_head) as usize)].hh_rh(); __av_mem[crate::ix::U((contrib_head) as usize)].set_hh_rh(__v1611); }
                        __av_mem[crate::ix::U((page_head) as usize)].set_hh_rh(null);
                        self.page_tail = page_head;
                    }
                }
                self.flush_node_list((*self.disc_ptr.at::<3>(crate::ix::U(((last_box_code) - 1) as usize))));
                self.disc_ptr[crate::ix::U(((last_box_code) - 1) as usize)] = null;
                self.ship_out(__av_eqtb[crate::ix::U(((27688i32) - 1) as usize)].hh_rh());
                __av_eqtb[crate::ix::U(((27688i32) - 1) as usize)].set_hh_rh(null);
            }
        }
        // §1190
    }

    /// \TeX\ is not always in vertical mode at the time `build_page`
    /// is called; the current mode reflects what \TeX\ should return to, after
    /// the contribution list has been emptied. A call on `build_page` should
    /// be immediately followed by ``goto big_switch`', which is \TeX's central
    /// control point.
    // §1172
    pub fn build_page(&mut self) {
        let mut p: halfword = 0; // §1172
        let mut q: halfword = 0; // §1172
        let mut r: halfword = 0; // §1172
        let mut b: i32 = 0; // §1172
        let mut c: i32 = 0; // §1172
        let mut pi: i32 = 0; // §1172
        let mut n: i32 = 0; // §1172
        let mut delta: scaled = 0; // §1172
        let mut h: scaled = 0; // §1172
        let mut w: scaled = 0; // §1172
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            if self.bm_rec_on {
                self.flashtex_bm_build_page();
            }
            if ((__av_mem[crate::ix::U((contrib_head) as usize)].hh_rh() == null) || self.output_active) {
                break 'l_exit_f;
            }
            loop {
                // goto labels: continue, L90, L80, done1, done
                let mut __goto_1: i32 = 0;
                'l_dispatch_1: loop {
                    if __goto_1 <= 0 {
                        p = __av_mem[crate::ix::U((contrib_head) as usize)].hh_rh();
                        // §1174
                        if (self.last_glue != max_halfword) {
                            self.delete_glue_ref(self.last_glue);
                        }
                        self.last_penalty = 0i32;
                        self.last_kern = 0i32;
                        self.last_node_type = (__av_mem[crate::ix::U((p) as usize)].hh_b0()).wrapping_add(1i32);
                        if (__av_mem[crate::ix::U((p) as usize)].hh_b0() == glue_node) {
                            {
                                self.last_glue = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_lh();
                                { let __ix1612 = self.last_glue; let __v1613 = (__av_mem[crate::ix::U((self.last_glue) as usize)].hh_rh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1612) as usize)].set_hh_rh(__v1613); }
                            }
                        } else {
                            {
                                self.last_glue = max_halfword;
                                if (__av_mem[crate::ix::U((p) as usize)].hh_b0() == penalty_node) {
                                    self.last_penalty = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].int();
                                } else {
                                    if (__av_mem[crate::ix::U((p) as usize)].hh_b0() == kern_node) {
                                        self.last_kern = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].int();
                                    }
                                }
                            }
                        }
                        // §1178
                        match __av_mem[crate::ix::U((p) as usize)].hh_b0() {
                            hlist_node | vlist_node | rule_node => {
                                if (self.page_contents < box_there) {
                                    // §1179
                                    {
                                        if (self.page_contents == empty) {
                                            self.freeze_page_specs(box_there);
                                        } else {
                                            self.page_contents = box_there;
                                        }
                                        q = self.new_skip_param(top_skip_code);
                                        if (__av_mem[crate::ix::U(((self.temp_ptr).wrapping_add(1i32)) as usize)].int() > __av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int()) {
                                            { let __ix1614 = (self.temp_ptr).wrapping_add(1i32); let __v1615 = (__av_mem[crate::ix::U(((self.temp_ptr).wrapping_add(1i32)) as usize)].int()).wrapping_sub(__av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int()); __av_mem[crate::ix::U((__ix1614) as usize)].set_int(__v1615); }
                                        } else {
                                            { let __ix1616 = (self.temp_ptr).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1616) as usize)].set_int(0i32); }
                                        }
                                        __av_mem[crate::ix::U((q) as usize)].set_hh_rh(p);
                                        __av_mem[crate::ix::U((contrib_head) as usize)].set_hh_rh(q);
                                        { __goto_1 = 0; continue 'l_dispatch_1; }
                                    }
                                } else {
                                    // §1180
                                    {
                                        { let __v1617 = (((*self.page_so_far.at::<8>(crate::ix::U((1i32) as usize)))).wrapping_add((*self.page_so_far.at::<8>(crate::ix::U((7i32) as usize))))).wrapping_add(__av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int()); self.page_so_far[crate::ix::U((1i32) as usize)] = __v1617; }
                                        { let __v1618 = __av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].int(); self.page_so_far[crate::ix::U((7i32) as usize)] = __v1618; }
                                        { __goto_1 = 2; continue 'l_dispatch_1; }
                                    }
                                }
                            }
                            whatsit_node => {
                                // §1178
                                if ((self.page_contents < box_there) && ((__av_mem[crate::ix::U((p) as usize)].hh_b1() == pdf_snapy_node) || (__av_mem[crate::ix::U((p) as usize)].hh_b1() == pdf_snapy_comp_node))) {
                                    {
                                        self.print(1386i32);
                                        { __goto_1 = 3; continue 'l_dispatch_1; }
                                    }
                                } else {
                                    // §1612
                                    {
                                        if ((__av_mem[crate::ix::U((p) as usize)].hh_b1() == pdf_refxform_node) || (__av_mem[crate::ix::U((p) as usize)].hh_b1() == pdf_refximage_node)) {
                                            {
                                                { let __v1619 = (((*self.page_so_far.at::<8>(crate::ix::U((1i32) as usize)))).wrapping_add((*self.page_so_far.at::<8>(crate::ix::U((7i32) as usize))))).wrapping_add(__av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].int()); self.page_so_far[crate::ix::U((1i32) as usize)] = __v1619; }
                                                { let __v1620 = __av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int(); self.page_so_far[crate::ix::U((7i32) as usize)] = __v1620; }
                                            }
                                        }
                                        { __goto_1 = 2; continue 'l_dispatch_1; }
                                    }
                                }
                            }
                            glue_node => {
                                // §1178
                                if (self.page_contents < box_there) {
                                    { __goto_1 = 3; continue 'l_dispatch_1; }
                                } else {
                                    if (__av_mem[crate::ix::U((self.page_tail) as usize)].hh_b0() < math_node) {
                                        pi = 0i32;
                                    } else {
                                        { __goto_1 = 1; continue 'l_dispatch_1; }
                                    }
                                }
                            }
                            kern_node => {
                                if (self.page_contents < box_there) {
                                    { __goto_1 = 3; continue 'l_dispatch_1; }
                                } else {
                                    if (__av_mem[crate::ix::U((p) as usize)].hh_rh() == null) {
                                        break 'l_exit_f;
                                    } else {
                                        if (__av_mem[crate::ix::U((__av_mem[crate::ix::U((p) as usize)].hh_rh()) as usize)].hh_b0() == glue_node) {
                                            pi = 0i32;
                                        } else {
                                            { __goto_1 = 1; continue 'l_dispatch_1; }
                                        }
                                    }
                                }
                            }
                            penalty_node => {
                                if (self.page_contents < box_there) {
                                    { __goto_1 = 3; continue 'l_dispatch_1; }
                                } else {
                                    pi = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].int();
                                }
                            }
                            mark_node => {
                                { __goto_1 = 2; continue 'l_dispatch_1; }
                            }
                            ins_node => {
                                // §1186
                                {
                                    if (self.page_contents == empty) {
                                        self.freeze_page_specs(inserts_only);
                                    }
                                    n = __av_mem[crate::ix::U((p) as usize)].hh_b1();
                                    r = page_ins_head;
                                    while (n >= __av_mem[crate::ix::U((__av_mem[crate::ix::U((r) as usize)].hh_rh()) as usize)].hh_b1()) {
                                        r = __av_mem[crate::ix::U((r) as usize)].hh_rh();
                                    }
                                    n = n;
                                    if (__av_mem[crate::ix::U((r) as usize)].hh_b1() != n) {
                                        // §1187
                                        {
                                            q = self.get_node(page_ins_node_size);
                                            { let __v1621 = __av_mem[crate::ix::U((r) as usize)].hh_rh(); __av_mem[crate::ix::U((q) as usize)].set_hh_rh(__v1621); }
                                            __av_mem[crate::ix::U((r) as usize)].set_hh_rh(q);
                                            r = q;
                                            __av_mem[crate::ix::U((r) as usize)].set_hh_b1(n);
                                            __av_mem[crate::ix::U((r) as usize)].set_hh_b0(inserting);
                                            self.ensure_vbox(n);
                                            if (__av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].hh_rh() == null) {
                                                __av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].set_int(0i32);
                                            } else {
                                                { let __v1622 = (__av_mem[crate::ix::U(((__av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].hh_rh()).wrapping_add(3i32)) as usize)].int()).wrapping_add(__av_mem[crate::ix::U(((__av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].hh_rh()).wrapping_add(2i32)) as usize)].int()); __av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].set_int(__v1622); }
                                            }
                                            __av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].set_hh_lh(null);
                                            q = __av_eqtb[crate::ix::U((((skip_base).wrapping_add(n)) - 1) as usize)].hh_rh();
                                            if (__av_eqtb[crate::ix::U((((count_base).wrapping_add(n)) - 1) as usize)].int() == 1000i32) {
                                                h = __av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int();
                                            } else {
                                                h = (self.x_over_n(__av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int(), 1000i32)).wrapping_mul(__av_eqtb[crate::ix::U((((count_base).wrapping_add(n)) - 1) as usize)].int());
                                            }
                                            { let __v1623 = (((*self.page_so_far.at::<8>(crate::ix::U((0i32) as usize)))).wrapping_sub(h)).wrapping_sub(__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int()); self.page_so_far[crate::ix::U((0i32) as usize)] = __v1623; }
                                            { let __ix1624 = (2i32).wrapping_add(__av_mem[crate::ix::U((q) as usize)].hh_b0()); let __v1625 = ((*self.page_so_far.at::<8>(crate::ix::U(((2i32).wrapping_add(__av_mem[crate::ix::U((q) as usize)].hh_b0())) as usize)))).wrapping_add(__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].int()); self.page_so_far[crate::ix::U((__ix1624) as usize)] = __v1625; }
                                            { let __v1626 = ((*self.page_so_far.at::<8>(crate::ix::U((6i32) as usize)))).wrapping_add(__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int()); self.page_so_far[crate::ix::U((6i32) as usize)] = __v1626; }
                                            if ((__av_mem[crate::ix::U((q) as usize)].hh_b1() != normal) && (__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int() != 0i32)) {
                                                {
                                                    {
                                                        self.dg_mark();
                                                        if (self.interaction == error_stop_mode) {
                                                        }
                                                        if self.file_line_error_style_p {
                                                            self.print_file_line();
                                                        } else {
                                                            self.print_nl(264i32);
                                                        }
                                                        self.print(1426i32);
                                                    }
                                                    self.print_esc(413i32);
                                                    self.print_int(((n) as i64));
                                                    {
                                                        self.help_ptr = 3i32;
                                                        self.help_line[crate::ix::U((2i32) as usize)] = 1427i32;
                                                        self.help_line[crate::ix::U((1i32) as usize)] = 1428i32;
                                                        self.help_line[crate::ix::U((0i32) as usize)] = 1345i32;
                                                    }
                                                    self.error();
                                                }
                                            }
                                        }
                                    }
                                    // §1186
                                    if (__av_mem[crate::ix::U((r) as usize)].hh_b0() == split_up) {
                                        self.insert_penalties = (self.insert_penalties).wrapping_add(__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].int());
                                    } else {
                                        {
                                            __av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].set_hh_rh(p);
                                            delta = ((((*self.page_so_far.at::<8>(crate::ix::U((0i32) as usize)))).wrapping_sub((*self.page_so_far.at::<8>(crate::ix::U((1i32) as usize))))).wrapping_sub((*self.page_so_far.at::<8>(crate::ix::U((7i32) as usize))))).wrapping_add((*self.page_so_far.at::<8>(crate::ix::U((6i32) as usize))));
                                            if (__av_eqtb[crate::ix::U((((count_base).wrapping_add(n)) - 1) as usize)].int() == 1000i32) {
                                                h = __av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int();
                                            } else {
                                                h = (self.x_over_n(__av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int(), 1000i32)).wrapping_mul(__av_eqtb[crate::ix::U((((count_base).wrapping_add(n)) - 1) as usize)].int());
                                            }
                                            if (((h <= 0i32) || (h <= delta)) && ((__av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int()).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int()) <= __av_eqtb[crate::ix::U((((scaled_base).wrapping_add(n)) - 1) as usize)].int())) {
                                                {
                                                    { let __v1627 = ((*self.page_so_far.at::<8>(crate::ix::U((0i32) as usize)))).wrapping_sub(h); self.page_so_far[crate::ix::U((0i32) as usize)] = __v1627; }
                                                    { let __v1628 = (__av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int()).wrapping_add(__av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int()); __av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].set_int(__v1628); }
                                                }
                                            } else {
                                                // §1188
                                                {
                                                    if (__av_eqtb[crate::ix::U((((count_base).wrapping_add(n)) - 1) as usize)].int() <= 0i32) {
                                                        w = max_dimen;
                                                    } else {
                                                        {
                                                            w = (((*self.page_so_far.at::<8>(crate::ix::U((0i32) as usize)))).wrapping_sub((*self.page_so_far.at::<8>(crate::ix::U((1i32) as usize))))).wrapping_sub((*self.page_so_far.at::<8>(crate::ix::U((7i32) as usize))));
                                                            if (__av_eqtb[crate::ix::U((((count_base).wrapping_add(n)) - 1) as usize)].int() != 1000i32) {
                                                                w = (self.x_over_n(w, __av_eqtb[crate::ix::U((((count_base).wrapping_add(n)) - 1) as usize)].int())).wrapping_mul(1000i32);
                                                            }
                                                        }
                                                    }
                                                    if (w > (__av_eqtb[crate::ix::U((((scaled_base).wrapping_add(n)) - 1) as usize)].int()).wrapping_sub(__av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int())) {
                                                        w = (__av_eqtb[crate::ix::U((((scaled_base).wrapping_add(n)) - 1) as usize)].int()).wrapping_sub(__av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int());
                                                    }
                                                    q = self.vert_break(__av_mem[crate::ix::U(((p).wrapping_add(4i32)) as usize)].hh_lh(), w, __av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].int());
                                                    { let __v1629 = (__av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int()).wrapping_add(self.best_height_plus_depth); __av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].set_int(__v1629); }
                                                    if (__av_eqtb[crate::ix::U(((29310i32) - 1) as usize)].int() > 0i32) {
                                                        // §1189
                                                        {
                                                            self.begin_diagnostic();
                                                            self.print_nl(1429i32);
                                                            self.print_int(((n) as i64));
                                                            self.print(1430i32);
                                                            self.print_scaled(w);
                                                            self.print_char(44i32);
                                                            self.print_scaled(self.best_height_plus_depth);
                                                            self.print(1358i32);
                                                            if (q == null) {
                                                                self.print_int((((10000i32).wrapping_neg()) as i64));
                                                            } else {
                                                                if (__av_mem[crate::ix::U((q) as usize)].hh_b0() == penalty_node) {
                                                                    self.print_int(((__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int()) as i64));
                                                                } else {
                                                                    self.print_char(48i32);
                                                                }
                                                            }
                                                            self.end_diagnostic(false);
                                                        }
                                                    }
                                                    // §1188
                                                    if (__av_eqtb[crate::ix::U((((count_base).wrapping_add(n)) - 1) as usize)].int() != 1000i32) {
                                                        self.best_height_plus_depth = (self.x_over_n(self.best_height_plus_depth, 1000i32)).wrapping_mul(__av_eqtb[crate::ix::U((((count_base).wrapping_add(n)) - 1) as usize)].int());
                                                    }
                                                    { let __v1630 = ((*self.page_so_far.at::<8>(crate::ix::U((0i32) as usize)))).wrapping_sub(self.best_height_plus_depth); self.page_so_far[crate::ix::U((0i32) as usize)] = __v1630; }
                                                    __av_mem[crate::ix::U((r) as usize)].set_hh_b0(split_up);
                                                    __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].set_hh_rh(q);
                                                    __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].set_hh_lh(p);
                                                    if (q == null) {
                                                        self.insert_penalties = (self.insert_penalties).wrapping_sub(10000i32);
                                                    } else {
                                                        if (__av_mem[crate::ix::U((q) as usize)].hh_b0() == penalty_node) {
                                                            self.insert_penalties = (self.insert_penalties).wrapping_add(__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int());
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    // §1186
                                    { __goto_1 = 2; continue 'l_dispatch_1; }
                                }
                            }
                            _ => {
                                // §1178
                                self.confusion(900i32);
                            }
                        }
                        // §1183
                        if (pi < inf_penalty) {
                            {
                                // §1185
                                if ((*self.page_so_far.at::<8>(crate::ix::U((1i32) as usize))) < (*self.page_so_far.at::<8>(crate::ix::U((0i32) as usize)))) {
                                    if ((((*self.page_so_far.at::<8>(crate::ix::U((3i32) as usize))) != 0i32) || ((*self.page_so_far.at::<8>(crate::ix::U((4i32) as usize))) != 0i32)) || ((*self.page_so_far.at::<8>(crate::ix::U((5i32) as usize))) != 0i32)) {
                                        b = 0i32;
                                    } else {
                                        b = self.badness(((*self.page_so_far.at::<8>(crate::ix::U((0i32) as usize)))).wrapping_sub((*self.page_so_far.at::<8>(crate::ix::U((1i32) as usize)))), (*self.page_so_far.at::<8>(crate::ix::U((2i32) as usize))));
                                    }
                                } else {
                                    if (((*self.page_so_far.at::<8>(crate::ix::U((1i32) as usize)))).wrapping_sub((*self.page_so_far.at::<8>(crate::ix::U((0i32) as usize)))) > (*self.page_so_far.at::<8>(crate::ix::U((6i32) as usize)))) {
                                        b = awful_bad;
                                    } else {
                                        b = self.badness(((*self.page_so_far.at::<8>(crate::ix::U((1i32) as usize)))).wrapping_sub((*self.page_so_far.at::<8>(crate::ix::U((0i32) as usize)))), (*self.page_so_far.at::<8>(crate::ix::U((6i32) as usize))));
                                    }
                                }
                                // §1183
                                if (b < awful_bad) {
                                    if (pi <= (10000i32).wrapping_neg()) {
                                        c = pi;
                                    } else {
                                        if (b < inf_bad) {
                                            c = ((b).wrapping_add(pi)).wrapping_add(self.insert_penalties);
                                        } else {
                                            c = deplorable;
                                        }
                                    }
                                } else {
                                    c = b;
                                }
                                if (self.insert_penalties >= 10000i32) {
                                    c = awful_bad;
                                }
                                if (__av_eqtb[crate::ix::U(((29310i32) - 1) as usize)].int() > 0i32) {
                                    // §1184
                                    {
                                        self.begin_diagnostic();
                                        self.print_nl(37i32);
                                        self.print(1354i32);
                                        self.print_totals();
                                        self.print(1424i32);
                                        self.print_scaled((*self.page_so_far.at::<8>(crate::ix::U((0i32) as usize))));
                                        self.print(1357i32);
                                        if (b == awful_bad) {
                                            self.print_char(42i32);
                                        } else {
                                            self.print_int(((b) as i64));
                                        }
                                        self.print(1358i32);
                                        self.print_int(((pi) as i64));
                                        self.print(1425i32);
                                        if (c == awful_bad) {
                                            self.print_char(42i32);
                                        } else {
                                            self.print_int(((c) as i64));
                                        }
                                        if (c <= self.least_page_cost) {
                                            self.print_char(35i32);
                                        }
                                        self.end_diagnostic(false);
                                    }
                                }
                                // §1183
                                if (c <= self.least_page_cost) {
                                    {
                                        self.best_page_break = p;
                                        self.best_size = (*self.page_so_far.at::<8>(crate::ix::U((0i32) as usize)));
                                        self.least_page_cost = c;
                                        r = __av_mem[crate::ix::U((page_ins_head) as usize)].hh_rh();
                                        while (r != page_ins_head) {
                                            {
                                                { let __v1631 = __av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].hh_rh(); __av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].set_hh_lh(__v1631); }
                                                r = __av_mem[crate::ix::U((r) as usize)].hh_rh();
                                            }
                                        }
                                    }
                                }
                                if ((c == awful_bad) || (pi <= (10000i32).wrapping_neg())) {
                                    {
                                        self.fire_up(p);
                                        if self.output_active {
                                            break 'l_exit_f;
                                        }
                                        { __goto_1 = 4; continue 'l_dispatch_1; }
                                    }
                                }
                            }
                        }
                        // §1175
                        if ((__av_mem[crate::ix::U((p) as usize)].hh_b0() < glue_node) || (__av_mem[crate::ix::U((p) as usize)].hh_b0() > kern_node)) {
                            { __goto_1 = 2; continue 'l_dispatch_1; }
                        }
                    }
                    if __goto_1 <= 1 { // L90
                        if (__av_mem[crate::ix::U((p) as usize)].hh_b0() == kern_node) {
                            // §1182
                            q = p;
                        } else {
                            {
                                q = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_lh();
                                { let __ix1632 = (2i32).wrapping_add(__av_mem[crate::ix::U((q) as usize)].hh_b0()); let __v1633 = ((*self.page_so_far.at::<8>(crate::ix::U(((2i32).wrapping_add(__av_mem[crate::ix::U((q) as usize)].hh_b0())) as usize)))).wrapping_add(__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].int()); self.page_so_far[crate::ix::U((__ix1632) as usize)] = __v1633; }
                                { let __v1634 = ((*self.page_so_far.at::<8>(crate::ix::U((6i32) as usize)))).wrapping_add(__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int()); self.page_so_far[crate::ix::U((6i32) as usize)] = __v1634; }
                                if ((__av_mem[crate::ix::U((q) as usize)].hh_b1() != normal) && (__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int() != 0i32)) {
                                    {
                                        {
                                            self.dg_mark();
                                            if (self.interaction == error_stop_mode) {
                                            }
                                            if self.file_line_error_style_p {
                                                self.print_file_line();
                                            } else {
                                                self.print_nl(264i32);
                                            }
                                            self.print(1422i32);
                                        }
                                        {
                                            self.help_ptr = 4i32;
                                            self.help_line[crate::ix::U((3i32) as usize)] = 1423i32;
                                            self.help_line[crate::ix::U((2i32) as usize)] = 1392i32;
                                            self.help_line[crate::ix::U((1i32) as usize)] = 1393i32;
                                            self.help_line[crate::ix::U((0i32) as usize)] = 1345i32;
                                        }
                                        self.error();
                                        r = self.new_spec(q);
                                        __av_mem[crate::ix::U((r) as usize)].set_hh_b1(normal);
                                        self.delete_glue_ref(q);
                                        __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_hh_lh(r);
                                        q = r;
                                    }
                                }
                            }
                        }
                        { let __v1635 = (((*self.page_so_far.at::<8>(crate::ix::U((1i32) as usize)))).wrapping_add((*self.page_so_far.at::<8>(crate::ix::U((7i32) as usize))))).wrapping_add(__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int()); self.page_so_far[crate::ix::U((1i32) as usize)] = __v1635; }
                        self.page_so_far[crate::ix::U((7i32) as usize)] = 0i32;
                    }
                    if __goto_1 <= 2 { // L80
                        // §1175
                        if ((*self.page_so_far.at::<8>(crate::ix::U((7i32) as usize))) > self.page_max_depth) {
                            // §1181
                            {
                                { let __v1636 = (((*self.page_so_far.at::<8>(crate::ix::U((1i32) as usize)))).wrapping_add((*self.page_so_far.at::<8>(crate::ix::U((7i32) as usize))))).wrapping_sub(self.page_max_depth); self.page_so_far[crate::ix::U((1i32) as usize)] = __v1636; }
                                { let __v1637 = self.page_max_depth; self.page_so_far[crate::ix::U((7i32) as usize)] = __v1637; }
                            }
                        }
                        // §1176
                        { let __ix1638 = self.page_tail; __av_mem[crate::ix::U((__ix1638) as usize)].set_hh_rh(p); }
                        self.page_tail = p;
                        { let __v1639 = __av_mem[crate::ix::U((p) as usize)].hh_rh(); __av_mem[crate::ix::U((contrib_head) as usize)].set_hh_rh(__v1639); }
                        __av_mem[crate::ix::U((p) as usize)].set_hh_rh(null);
                        { __goto_1 = 4; continue 'l_dispatch_1; }
                    }
                    if __goto_1 <= 3 { // done1
                        // §1175
                        { let __v1640 = __av_mem[crate::ix::U((p) as usize)].hh_rh(); __av_mem[crate::ix::U((contrib_head) as usize)].set_hh_rh(__v1640); }
                        // §1177
                        __av_mem[crate::ix::U((p) as usize)].set_hh_rh(null);
                        if (__av_eqtb[crate::ix::U(((29386i32) - 1) as usize)].int() > 0i32) {
                            {
                                if ((*self.disc_ptr.at::<3>(crate::ix::U(((last_box_code) - 1) as usize))) == null) {
                                    self.disc_ptr[crate::ix::U(((last_box_code) - 1) as usize)] = p;
                                } else {
                                    { let __ix1641 = (*self.disc_ptr.at::<3>(crate::ix::U(((copy_code) - 1) as usize))); __av_mem[crate::ix::U((__ix1641) as usize)].set_hh_rh(p); }
                                }
                                self.disc_ptr[crate::ix::U(((copy_code) - 1) as usize)] = p;
                            }
                        } else {
                            self.flush_node_list(p);
                        }
                    }
                    if __goto_1 <= 4 { // done
                        // §1175
                    }
                    break 'l_dispatch_1;
                }
                if (__av_mem[crate::ix::U((contrib_head) as usize)].hh_rh() == null) { break; }
            }
            // §1173
            if (self.nest_ptr == 0i32) {
                self.cur_list.tail_field = contrib_head;
            } else {
                self.nest[crate::ix::U((0i32) as usize)].tail_field = contrib_head;
            }
        }
        // §1172
        if (self.ckpt_on_segment != 0i32) {
            if (self.ckpt_request == 0i32) {
                if (!self.output_active) {
                    self.ckpt_request = self.ckpt_on_segment;
                }
            }
        }
    }

    /// @<Declare act...
    // §1222
    pub fn app_space(&mut self) {
        let mut q: halfword = 0; // §1222
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if ((self.cur_list.aux_field.hh_lh() >= 2000i32) && (__av_eqtb[crate::ix::U(((26641i32) - 1) as usize)].hh_rh() != zero_glue)) {
            q = self.new_param_glue(xspace_skip_code);
        } else {
            {
                if (__av_eqtb[crate::ix::U(((26640i32) - 1) as usize)].hh_rh() != zero_glue) {
                    self.main_p = __av_eqtb[crate::ix::U(((26640i32) - 1) as usize)].hh_rh();
                } else {
                    // §1221
                    {
                        self.main_p = (*self.font_glue.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U(((cur_font_loc) - 1) as usize)].hh_rh()) as usize)));
                        if (self.main_p == null) {
                            {
                                self.main_p = self.new_spec(zero_glue);
                                self.main_k = ((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U(((cur_font_loc) - 1) as usize)].hh_rh()) as usize)))).wrapping_add(2i32);
                                { let __ix1642 = (self.main_p).wrapping_add(1i32); let __v1643 = (*self.font_info.at::<8000001>(crate::ix::U((self.main_k) as usize))).int(); __av_mem[crate::ix::U((__ix1642) as usize)].set_int(__v1643); }
                                { let __ix1644 = (self.main_p).wrapping_add(2i32); let __v1645 = (*self.font_info.at::<8000001>(crate::ix::U(((self.main_k).wrapping_add(1i32)) as usize))).int(); __av_mem[crate::ix::U((__ix1644) as usize)].set_int(__v1645); }
                                { let __ix1646 = (self.main_p).wrapping_add(3i32); let __v1647 = (*self.font_info.at::<8000001>(crate::ix::U(((self.main_k).wrapping_add(2i32)) as usize))).int(); __av_mem[crate::ix::U((__ix1646) as usize)].set_int(__v1647); }
                                { let __ix1648 = __av_eqtb[crate::ix::U(((cur_font_loc) - 1) as usize)].hh_rh(); let __v1649 = self.main_p; self.font_glue[crate::ix::U((__ix1648) as usize)] = __v1649; }
                            }
                        }
                    }
                }
                // §1222
                self.main_p = self.new_spec(self.main_p);
                // §1223
                if (self.cur_list.aux_field.hh_lh() >= 2000i32) {
                    { let __ix1650 = (self.main_p).wrapping_add(1i32); let __v1651 = (__av_mem[crate::ix::U(((self.main_p).wrapping_add(1i32)) as usize)].int()).wrapping_add((*self.font_info.at::<8000001>(crate::ix::U(((extra_space_code).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U(((cur_font_loc) - 1) as usize)].hh_rh()) as usize))))) as usize))).int()); __av_mem[crate::ix::U((__ix1650) as usize)].set_int(__v1651); }
                }
                { let __ix1652 = (self.main_p).wrapping_add(2i32); let __v1653 = self.xn_over_d(__av_mem[crate::ix::U(((self.main_p).wrapping_add(2i32)) as usize)].int(), self.cur_list.aux_field.hh_lh(), 1000i32); __av_mem[crate::ix::U((__ix1652) as usize)].set_int(__v1653); }
                { let __ix1654 = (self.main_p).wrapping_add(3i32); let __v1655 = self.xn_over_d(__av_mem[crate::ix::U(((self.main_p).wrapping_add(3i32)) as usize)].int(), 1000i32, self.cur_list.aux_field.hh_lh()); __av_mem[crate::ix::U((__ix1654) as usize)].set_int(__v1655); }
                // §1222
                q = self.new_glue(self.main_p);
                { let __ix1656 = self.main_p; __av_mem[crate::ix::U((__ix1656) as usize)].set_hh_rh(null); }
            }
        }
        { let __ix1657 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1657) as usize)].set_hh_rh(q); }
        self.cur_list.tail_field = q;
    }

    /// @<Declare action...
    // §1226
    pub fn insert_dollar_sign(&mut self) {
        self.back_input();
        self.cur_tok = 804i32;
        {
            self.dg_mark();
            if (self.interaction == error_stop_mode) {
            }
            if self.file_line_error_style_p {
                self.print_file_line();
            } else {
                self.print_nl(264i32);
            }
            self.print(1444i32);
        }
        {
            self.help_ptr = 2i32;
            self.help_line[crate::ix::U((1i32) as usize)] = 1445i32;
            self.help_line[crate::ix::U((0i32) as usize)] = 1446i32;
        }
        self.ins_error();
    }

    /// The ``you_cant`' procedure prints a line saying that the current command
    /// is illegal in the current mode; it identifies these things symbolically.
    /// @<Declare action...
    // §1228
    pub fn you_cant(&mut self) {
        {
            self.dg_mark();
            if (self.interaction == error_stop_mode) {
            }
            if self.file_line_error_style_p {
                self.print_file_line();
            } else {
                self.print_nl(264i32);
            }
            self.print(797i32);
        }
        self.print_cmd_chr(self.cur_cmd, self.cur_chr);
        self.print_in_mode(self.cur_list.mode_field);
    }

    /// @<Declare act...
    // §1229
    pub fn report_illegal_case(&mut self) {
        self.you_cant();
        {
            self.help_ptr = 4i32;
            self.help_line[crate::ix::U((3i32) as usize)] = 1447i32;
            self.help_line[crate::ix::U((2i32) as usize)] = 1448i32;
            self.help_line[crate::ix::U((1i32) as usize)] = 1449i32;
            self.help_line[crate::ix::U((0i32) as usize)] = 1450i32;
        }
        self.error();
    }

    /// Some operations are allowed only in privileged modes, i.e., in cases
    /// that `mode>0`. The `privileged` function is used to detect violations
    /// of this rule; it issues an error message and returns `false` if the
    /// current `mode` is negative.
    /// @<Declare act...
    // §1230
    pub fn privileged(&mut self) -> bool {
        let mut privileged: bool = false;
        if (self.cur_list.mode_field > 0i32) {
            privileged = true;
        } else {
            {
                self.report_illegal_case();
                privileged = false;
            }
        }
        privileged
    }

    /// We don't want to leave `main_control` immediately when a `stop` command
    /// is sensed, because it may be necessary to invoke an \.{\\output} routine
    /// several times before things really grind to a halt. (The output routine
    /// might even say `\.{\\gdef\\end\{...\}}', to prolong the life of the job.)
    /// Therefore `its_all_over` is `true` only when the current page
    /// and contribution list are empty, and when the last output was not a
    /// ``dead cycle.''
    /// @<Declare act...
    // §1233
    pub fn its_all_over(&mut self) -> bool {
        let mut its_all_over: bool = false;
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            if self.privileged() {
                {
                    if (((page_head == self.page_tail) && (self.cur_list.head_field == self.cur_list.tail_field)) && (self.dead_cycles == 0i32)) {
                        {
                            its_all_over = true;
                            break 'l_exit_f;
                        }
                    }
                    self.back_input();
                    {
                        self.prev_tail = self.cur_list.tail_field;
                        { let __ix1658 = self.cur_list.tail_field; let __v1659 = self.new_null_box(); __av_mem[crate::ix::U((__ix1658) as usize)].set_hh_rh(__v1659); }
                        self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                    }
                    { let __ix1660 = (self.cur_list.tail_field).wrapping_add(1i32); let __v1661 = __av_eqtb[crate::ix::U(((29906i32) - 1) as usize)].int(); __av_mem[crate::ix::U((__ix1660) as usize)].set_int(__v1661); }
                    {
                        self.prev_tail = self.cur_list.tail_field;
                        { let __ix1662 = self.cur_list.tail_field; let __v1663 = self.new_glue(fill_glue); __av_mem[crate::ix::U((__ix1662) as usize)].set_hh_rh(__v1663); }
                        self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                    }
                    {
                        self.prev_tail = self.cur_list.tail_field;
                        { let __ix1664 = self.cur_list.tail_field; let __v1665 = self.new_penalty((1073741824i32).wrapping_neg()); __av_mem[crate::ix::U((__ix1664) as usize)].set_hh_rh(__v1665); }
                        self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                    }
                    self.build_page();
                }
            }
            its_all_over = false;
        }
        its_all_over
    }

    /// All the work relating to glue creation has been relegated to the
    /// following subroutine. It does not call `build_page`, because it is
    /// used in at least one place where that would be a mistake.
    /// @<Declare action...
    // §1239
    pub fn append_glue(&mut self) {
        let mut s: small_number = 0; // §1239
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        s = self.cur_chr;
        match s {
            fil_code => {
                self.cur_val = fil_glue;
            }
            fill_code => {
                self.cur_val = fill_glue;
            }
            ss_code => {
                self.cur_val = ss_glue;
            }
            fil_neg_code => {
                self.cur_val = fil_neg_glue;
            }
            skip_code => {
                self.scan_glue(glue_val);
            }
            mskip_code => {
                self.scan_glue(mu_val);
            }
            _ => {}
        }
        {
            self.prev_tail = self.cur_list.tail_field;
            { let __ix1666 = self.cur_list.tail_field; let __v1667 = self.new_glue(self.cur_val); __av_mem[crate::ix::U((__ix1666) as usize)].set_hh_rh(__v1667); }
            self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
        }
        if (s >= skip_code) {
            {
                { let __ix1668 = self.cur_val; let __v1669 = (__av_mem[crate::ix::U((self.cur_val) as usize)].hh_rh()).wrapping_sub(1i32); __av_mem[crate::ix::U((__ix1668) as usize)].set_hh_rh(__v1669); }
                if (s > skip_code) {
                    { let __ix1670 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1670) as usize)].set_hh_b1(mu_glue); }
                }
            }
        }
    }

    /// @<Declare act...
    // §1240
    pub fn append_kern(&mut self) {
        let mut s: quarterword = 0; // §1240
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        s = self.cur_chr;
        self.scan_dimen((s == mu_glue), false, false);
        {
            self.prev_tail = self.cur_list.tail_field;
            { let __ix1671 = self.cur_list.tail_field; let __v1672 = self.new_kern(self.cur_val); __av_mem[crate::ix::U((__ix1671) as usize)].set_hh_rh(__v1672); }
            self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
        }
        { let __ix1673 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1673) as usize)].set_hh_b1(s); }
    }

    /// We have to deal with errors in which braces and such things are not
    /// properly nested. Sometimes the user makes an error of commission by
    /// inserting an extra symbol, but sometimes the user makes an error of omission.
    /// \TeX\ can't always tell one from the other, so it makes a guess and tries
    /// to avoid getting into a loop.
    /// The `off_save` routine is called when the current group code is wrong. It tries
    /// to insert something into the user's input that will help clean off
    /// the top level.
    /// @<Declare act...
    // §1243
    pub fn off_save(&mut self) {
        let mut p: halfword = 0; // §1243
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if (self.cur_group == bottom_level) {
            // §1245
            {
                {
                    self.dg_mark();
                    if (self.interaction == error_stop_mode) {
                    }
                    if self.file_line_error_style_p {
                        self.print_file_line();
                    } else {
                        self.print_nl(264i32);
                    }
                    self.print(944i32);
                }
                self.print_cmd_chr(self.cur_cmd, self.cur_chr);
                {
                    self.help_ptr = 1i32;
                    self.help_line[crate::ix::U((0i32) as usize)] = 1468i32;
                }
                self.error();
            }
        } else {
            // §1243
            {
                self.back_input();
                p = self.get_avail();
                __av_mem[crate::ix::U((temp_head) as usize)].set_hh_rh(p);
                {
                    self.dg_mark();
                    if (self.interaction == error_stop_mode) {
                    }
                    if self.file_line_error_style_p {
                        self.print_file_line();
                    } else {
                        self.print_nl(264i32);
                    }
                    self.print(723i32);
                }
                // §1244
                match self.cur_group {
                    semi_simple_group => {
                        {
                            __av_mem[crate::ix::U((p) as usize)].set_hh_lh(19611i32);
                            self.print_esc(602i32);
                        }
                    }
                    math_shift_group => {
                        {
                            __av_mem[crate::ix::U((p) as usize)].set_hh_lh(804i32);
                            self.print_char(36i32);
                        }
                    }
                    math_left_group => {
                        {
                            __av_mem[crate::ix::U((p) as usize)].set_hh_lh(19612i32);
                            { let __v1674 = self.get_avail(); __av_mem[crate::ix::U((p) as usize)].set_hh_rh(__v1674); }
                            p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                            __av_mem[crate::ix::U((p) as usize)].set_hh_lh(3118i32);
                            self.print_esc(1467i32);
                        }
                    }
                    _ => {
                        {
                            __av_mem[crate::ix::U((p) as usize)].set_hh_lh(637i32);
                            self.print_char(125i32);
                        }
                    }
                }
                // §1243
                self.print(724i32);
                self.begin_token_list(__av_mem[crate::ix::U((temp_head) as usize)].hh_rh(), inserted);
                {
                    self.help_ptr = 5i32;
                    self.help_line[crate::ix::U((4i32) as usize)] = 1462i32;
                    self.help_line[crate::ix::U((3i32) as usize)] = 1463i32;
                    self.help_line[crate::ix::U((2i32) as usize)] = 1464i32;
                    self.help_line[crate::ix::U((1i32) as usize)] = 1465i32;
                    self.help_line[crate::ix::U((0i32) as usize)] = 1466i32;
                }
                self.error();
            }
        }
    }

    /// @<Declare act...
    // §1248
    pub fn extra_right_brace(&mut self) {
        {
            self.dg_mark();
            if (self.interaction == error_stop_mode) {
            }
            if self.file_line_error_style_p {
                self.print_file_line();
            } else {
                self.print_nl(264i32);
            }
            self.print(1473i32);
        }
        match self.cur_group {
            semi_simple_group => {
                self.print_esc(602i32);
            }
            math_shift_group => {
                self.print_char(36i32);
            }
            math_left_group => {
                self.print_esc(1299i32);
            }
            _ => {}
        }
        {
            self.help_ptr = 5i32;
            self.help_line[crate::ix::U((4i32) as usize)] = 1474i32;
            self.help_line[crate::ix::U((3i32) as usize)] = 1475i32;
            self.help_line[crate::ix::U((2i32) as usize)] = 1476i32;
            self.help_line[crate::ix::U((1i32) as usize)] = 1477i32;
            self.help_line[crate::ix::U((0i32) as usize)] = 1478i32;
        }
        self.error();
        self.align_state = (self.align_state).wrapping_add(1i32);
    }

    /// Here is where we clear the parameters that are supposed to revert to their
    /// default values after every paragraph and when internal vertical mode is entered.
    /// @<Declare act...
    // §1249
    pub fn normal_paragraph(&mut self) {
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        if (__av_eqtb[crate::ix::U(((29296i32) - 1) as usize)].int() != 0i32) {
            self.eq_word_define(29296i32, 0i32);
        }
        if (__av_eqtb[crate::ix::U(((29920i32) - 1) as usize)].int() != 0i32) {
            self.eq_word_define(29920i32, 0i32);
        }
        if (__av_eqtb[crate::ix::U(((29318i32) - 1) as usize)].int() != 1i32) {
            self.eq_word_define(29318i32, 1i32);
        }
        if (__av_eqtb[crate::ix::U(((par_shape_loc) - 1) as usize)].hh_rh() != null) {
            self.eq_define(par_shape_loc, shape_ref, null);
        }
        if (__av_eqtb[crate::ix::U(((inter_line_penalties_loc) - 1) as usize)].hh_rh() != null) {
            self.eq_define(inter_line_penalties_loc, shape_ref, null);
        }
    }

    /// The `box_end` procedure does the right thing with `cur_box`, if
    /// `box_context` represents the context as explained above.
    /// @<Declare act...
    // §1254
    pub fn box_end(&mut self, mut box_context: i32) {
        let mut p: halfword = 0; // §1254
        let mut a: small_number = 0; // §1254
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if (box_context < box_flag) {
            // §1255
            {
                if (self.cur_box != null) {
                    {
                        { let __ix1675 = (self.cur_box).wrapping_add(4i32); __av_mem[crate::ix::U((__ix1675) as usize)].set_int(box_context); }
                        if ((self.cur_list.mode_field).wrapping_abs() == vmode) {
                            {
                                if (self.pre_adjust_tail != null) {
                                    {
                                        if (pre_adjust_head != self.pre_adjust_tail) {
                                            {
                                                { let __ix1676 = self.cur_list.tail_field; let __v1677 = __av_mem[crate::ix::U((pre_adjust_head) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1676) as usize)].set_hh_rh(__v1677); }
                                                self.cur_list.tail_field = self.pre_adjust_tail;
                                            }
                                        }
                                        self.pre_adjust_tail = null;
                                    }
                                }
                                self.append_to_vlist(self.cur_box);
                                if (self.adjust_tail != null) {
                                    {
                                        if (adjust_head != self.adjust_tail) {
                                            {
                                                { let __ix1678 = self.cur_list.tail_field; let __v1679 = __av_mem[crate::ix::U((adjust_head) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1678) as usize)].set_hh_rh(__v1679); }
                                                self.cur_list.tail_field = self.adjust_tail;
                                            }
                                        }
                                        self.adjust_tail = null;
                                    }
                                }
                                if (self.cur_list.mode_field > 0i32) {
                                    self.build_page();
                                }
                            }
                        } else {
                            {
                                if ((self.cur_list.mode_field).wrapping_abs() == hmode) {
                                    self.cur_list.aux_field.set_hh_lh(1000i32);
                                } else {
                                    {
                                        p = self.new_noad();
                                        __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_hh_rh(sub_box);
                                        { let __v1680 = self.cur_box; __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_hh_lh(__v1680); }
                                        self.cur_box = p;
                                    }
                                }
                                { let __ix1681 = self.cur_list.tail_field; let __v1682 = self.cur_box; __av_mem[crate::ix::U((__ix1681) as usize)].set_hh_rh(__v1682); }
                                self.cur_list.tail_field = self.cur_box;
                            }
                        }
                    }
                }
            }
        } else {
            // §1254
            if (box_context < ship_out_flag) {
                // §1256
                {
                    if (box_context < global_box_flag) {
                        {
                            self.cur_val = (box_context).wrapping_sub(1073741824i32);
                            a = 0i32;
                        }
                    } else {
                        {
                            self.cur_val = (box_context).wrapping_sub(1073774592i32);
                            a = 4i32;
                        }
                    }
                    if (self.cur_val < 256i32) {
                        if (a >= 4i32) {
                            self.geq_define((box_base).wrapping_add(self.cur_val), box_ref, self.cur_box);
                        } else {
                            self.eq_define((box_base).wrapping_add(self.cur_val), box_ref, self.cur_box);
                        }
                    } else {
                        {
                            self.find_sa_element(box_val, self.cur_val, true);
                            if (a >= 4i32) {
                                self.gsa_def(self.cur_ptr, self.cur_box);
                            } else {
                                self.sa_def(self.cur_ptr, self.cur_box);
                            }
                        }
                    }
                }
            } else {
                // §1254
                if (self.cur_box != null) {
                    if (box_context > ship_out_flag) {
                        // §1257
                        {
                            // §431
                            loop {
                                self.get_x_token();
                                if ((self.cur_cmd != spacer) && (self.cur_cmd != relax)) { break; }
                            }
                            // §1257
                            if (((self.cur_cmd == hskip) && ((self.cur_list.mode_field).wrapping_abs() != vmode)) || ((self.cur_cmd == vskip) && ((self.cur_list.mode_field).wrapping_abs() == vmode))) {
                                {
                                    self.append_glue();
                                    { let __ix1683 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1683) as usize)].set_hh_b1((box_context).wrapping_sub(1073807261i32)); }
                                    { let __ix1684 = (self.cur_list.tail_field).wrapping_add(1i32); let __v1685 = self.cur_box; __av_mem[crate::ix::U((__ix1684) as usize)].set_hh_rh(__v1685); }
                                }
                            } else {
                                {
                                    {
                                        self.dg_mark();
                                        if (self.interaction == error_stop_mode) {
                                        }
                                        if self.file_line_error_style_p {
                                            self.print_file_line();
                                        } else {
                                            self.print_nl(264i32);
                                        }
                                        self.print(1491i32);
                                    }
                                    {
                                        self.help_ptr = 3i32;
                                        self.help_line[crate::ix::U((2i32) as usize)] = 1492i32;
                                        self.help_line[crate::ix::U((1i32) as usize)] = 1493i32;
                                        self.help_line[crate::ix::U((0i32) as usize)] = 1494i32;
                                    }
                                    self.back_error();
                                    self.flush_node_list(self.cur_box);
                                }
                            }
                        }
                    } else {
                        // §1254
                        self.ship_out(self.cur_box);
                    }
                }
            }
        }
    }

    /// Now that we can see what eventually happens to boxes, we can consider
    /// the first steps in their creation. The `begin_box` routine is called when
    /// `box_context` is a context specification, `cur_chr` specifies the type of
    /// box desired, and `cur_cmd=make_box`.
    /// @<Declare act...
    // §1258
    pub fn begin_box(&mut self, mut box_context: i32) {
        let mut p: halfword = 0; // §1258
        let mut q: halfword = 0; // §1258
        let mut r: halfword = 0; // §1258
        let mut fm: bool = false; // §1258
        let mut tx: halfword = 0; // §1258
        let mut m: quarterword = 0; // §1258
        let mut k: halfword = 0; // §1258
        let mut n: halfword = 0; // §1258
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            if self.bm_rec_on {
                self.flashtex_bm_begin_box();
            }
            match self.cur_chr {
                box_code => {
                    {
                        self.scan_register_num();
                        {
                            if self.bm_rec_on {
                                self.flashtex_bm_box(self.cur_val);
                            }
                            if (self.cur_val < 256i32) {
                                self.cur_box = __av_eqtb[crate::ix::U((((box_base).wrapping_add(self.cur_val)) - 1) as usize)].hh_rh();
                            } else {
                                {
                                    self.find_sa_element(box_val, self.cur_val, false);
                                    if (self.cur_ptr == null) {
                                        self.cur_box = null;
                                    } else {
                                        self.cur_box = __av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(1i32)) as usize)].hh_rh();
                                    }
                                }
                            }
                        }
                        if (self.cur_val < 256i32) {
                            { let __ix1686 = (box_base).wrapping_add(self.cur_val); __av_eqtb[crate::ix::U(((__ix1686) - 1) as usize)].set_hh_rh(null); }
                        } else {
                            {
                                self.find_sa_element(box_val, self.cur_val, false);
                                if (self.cur_ptr != null) {
                                    {
                                        { let __ix1687 = (self.cur_ptr).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1687) as usize)].set_hh_rh(null); }
                                        { let __ix1688 = (self.cur_ptr).wrapping_add(1i32); let __v1689 = (__av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(1i32)) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1688) as usize)].set_hh_lh(__v1689); }
                                        self.delete_sa_ref(self.cur_ptr);
                                    }
                                }
                            }
                        }
                        if self.bm_rec_on {
                            self.flashtex_bm_box_use(self.cur_val, 3i32);
                        }
                    }
                }
                copy_code => {
                    {
                        self.scan_register_num();
                        {
                            if self.bm_rec_on {
                                self.flashtex_bm_box(self.cur_val);
                            }
                            if (self.cur_val < 256i32) {
                                q = __av_eqtb[crate::ix::U((((box_base).wrapping_add(self.cur_val)) - 1) as usize)].hh_rh();
                            } else {
                                {
                                    self.find_sa_element(box_val, self.cur_val, false);
                                    if (self.cur_ptr == null) {
                                        q = null;
                                    } else {
                                        q = __av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(1i32)) as usize)].hh_rh();
                                    }
                                }
                            }
                        }
                        if self.bm_rec_on {
                            self.flashtex_bm_box_use(self.cur_val, 4i32);
                        }
                        self.cur_box = null;
                        if (q != null) {
                            if (box_context == (box_flag).wrapping_add(self.cur_val)) {
                                if self.bm_on {
                                    if (!self.bm_rec_on) {
                                        if (!self.intr_rec_on) {
                                            if (__av_eqtb[crate::ix::U(((29379i32) - 1) as usize)].int() <= 0i32) {
                                                if self.flashtex_box_self() {
                                                    if (self.cur_val < 256i32) {
                                                        {
                                                            if (__av_eqtb[crate::ix::U((((box_base).wrapping_add(self.cur_val)) - 1) as usize)].hh_b1() == self.cur_level) {
                                                                {
                                                                    self.cur_box = q;
                                                                    { let __ix1690 = (box_base).wrapping_add(self.cur_val); __av_eqtb[crate::ix::U(((__ix1690) - 1) as usize)].set_hh_rh(null); }
                                                                }
                                                            }
                                                        }
                                                    } else {
                                                        if (__av_mem[crate::ix::U((self.cur_ptr) as usize)].hh_b1() == self.cur_level) {
                                                            {
                                                                self.cur_box = q;
                                                                { let __ix1691 = (self.cur_ptr).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1691) as usize)].set_hh_rh(null); }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if (self.cur_box == null) {
                            self.cur_box = self.copy_node_list(q);
                        }
                        if self.bm_rec_on {
                            self.flashtex_bm_copied(self.cur_val, self.cur_box);
                        }
                    }
                }
                last_box_code => {
                    // §1259
                    {
                        self.cur_box = null;
                        if ((self.cur_list.mode_field).wrapping_abs() == mmode) {
                            {
                                self.you_cant();
                                {
                                    self.help_ptr = 1i32;
                                    self.help_line[crate::ix::U((0i32) as usize)] = 1496i32;
                                }
                                self.error();
                            }
                        } else {
                            if ((self.cur_list.mode_field == vmode) && (self.cur_list.head_field == self.cur_list.tail_field)) {
                                {
                                    self.you_cant();
                                    {
                                        self.help_ptr = 2i32;
                                        self.help_line[crate::ix::U((1i32) as usize)] = 1497i32;
                                        self.help_line[crate::ix::U((0i32) as usize)] = 1498i32;
                                    }
                                    self.error();
                                }
                            } else {
                                {
                                    'l_done_f: {
                                        tx = self.cur_list.tail_field;
                                        if (!(tx >= self.hi_mem_min)) {
                                            if ((__av_mem[crate::ix::U((tx) as usize)].hh_b0() == math_node) && (__av_mem[crate::ix::U((tx) as usize)].hh_b1() == end_M_code)) {
                                                {
                                                    r = self.cur_list.head_field;
                                                    loop {
                                                        q = r;
                                                        r = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                                                        if (r == tx) { break; }
                                                    }
                                                    tx = q;
                                                }
                                            }
                                        }
                                        if (!(tx >= self.hi_mem_min)) {
                                            if ((__av_mem[crate::ix::U((tx) as usize)].hh_b0() == hlist_node) || (__av_mem[crate::ix::U((tx) as usize)].hh_b0() == vlist_node)) {
                                                // §1260
                                                {
                                                    q = self.cur_list.head_field;
                                                    p = null;
                                                    loop {
                                                        r = p;
                                                        p = q;
                                                        fm = false;
                                                        if (!(q >= self.hi_mem_min)) {
                                                            if (__av_mem[crate::ix::U((q) as usize)].hh_b0() == disc_node) {
                                                                {
                                                                    {
                                                                        let __for_end_17 = __av_mem[crate::ix::U((q) as usize)].hh_b1();
                                                                        m = 1i32;
                                                                        while m <= __for_end_17 {
                                                                            p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                                                                            m = m.wrapping_add(1);
                                                                        }
                                                                    }
                                                                    if (p == tx) {
                                                                        break 'l_done_f;
                                                                    }
                                                                }
                                                            } else {
                                                                if ((__av_mem[crate::ix::U((q) as usize)].hh_b0() == math_node) && (__av_mem[crate::ix::U((q) as usize)].hh_b1() == begin_M_code)) {
                                                                    fm = true;
                                                                }
                                                            }
                                                        }
                                                        q = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                                                        if (q == tx) { break; }
                                                    }
                                                    q = __av_mem[crate::ix::U((tx) as usize)].hh_rh();
                                                    __av_mem[crate::ix::U((p) as usize)].set_hh_rh(q);
                                                    __av_mem[crate::ix::U((tx) as usize)].set_hh_rh(null);
                                                    if (q == null) {
                                                        if fm {
                                                            self.confusion(1495i32);
                                                        } else {
                                                            self.cur_list.tail_field = p;
                                                        }
                                                    } else {
                                                        if fm {
                                                            {
                                                                self.cur_list.tail_field = r;
                                                                __av_mem[crate::ix::U((r) as usize)].set_hh_rh(null);
                                                                self.flush_node_list(p);
                                                            }
                                                        }
                                                    }
                                                    self.cur_box = tx;
                                                    { let __ix1692 = (self.cur_box).wrapping_add(4i32); __av_mem[crate::ix::U((__ix1692) as usize)].set_int(0i32); }
                                                }
                                            }
                                        }
                                    }
                                    // §1259
                                }
                            }
                        }
                    }
                }
                vsplit_code => {
                    // §1261
                    {
                        self.scan_register_num();
                        n = self.cur_val;
                        if (!self.scan_keyword(1258i32)) {
                            {
                                {
                                    self.dg_mark();
                                    if (self.interaction == error_stop_mode) {
                                    }
                                    if self.file_line_error_style_p {
                                        self.print_file_line();
                                    } else {
                                        self.print_nl(264i32);
                                    }
                                    self.print(1499i32);
                                }
                                {
                                    self.help_ptr = 2i32;
                                    self.help_line[crate::ix::U((1i32) as usize)] = 1500i32;
                                    self.help_line[crate::ix::U((0i32) as usize)] = 1501i32;
                                }
                                self.error();
                            }
                        }
                        self.scan_dimen(false, false, false);
                        self.cur_box = self.vsplit(n, self.cur_val);
                    }
                }
                _ => {
                    // §1262
                    {
                        k = (self.cur_chr).wrapping_sub(4i32);
                        { let __ix1693 = (self.save_ptr).wrapping_add(0i32); self.save_stack[crate::ix::U((__ix1693) as usize)].set_int(box_context); }
                        if (k == hmode) {
                            if ((box_context < box_flag) && ((self.cur_list.mode_field).wrapping_abs() == vmode)) {
                                self.scan_spec(adjusted_hbox_group, true);
                            } else {
                                self.scan_spec(hbox_group, true);
                            }
                        } else {
                            {
                                if (k == vmode) {
                                    self.scan_spec(vbox_group, true);
                                } else {
                                    {
                                        self.scan_spec(vtop_group, true);
                                        k = vmode;
                                    }
                                }
                                self.normal_paragraph();
                            }
                        }
                        self.push_nest();
                        self.cur_list.mode_field = (k).wrapping_neg();
                        if (k == vmode) {
                            {
                                { let __v1694 = __av_eqtb[crate::ix::U(((29935i32) - 1) as usize)].int(); self.cur_list.aux_field.set_int(__v1694); }
                                if (__av_eqtb[crate::ix::U(((every_vbox_loc) - 1) as usize)].hh_rh() != null) {
                                    self.begin_token_list(__av_eqtb[crate::ix::U(((every_vbox_loc) - 1) as usize)].hh_rh(), every_vbox_text);
                                }
                            }
                        } else {
                            {
                                self.cur_list.aux_field.set_hh_lh(1000i32);
                                if (__av_eqtb[crate::ix::U(((every_hbox_loc) - 1) as usize)].hh_rh() != null) {
                                    self.begin_token_list(__av_eqtb[crate::ix::U(((every_hbox_loc) - 1) as usize)].hh_rh(), every_hbox_text);
                                }
                            }
                        }
                        break 'l_exit_f;
                    }
                }
            }
            // §1258
            self.box_end(box_context);
        }
    }

    /// @<Declare act...
    // §1263
    pub fn scan_box(&mut self, mut box_context: i32) {
        // §431
        loop {
            self.get_x_token();
            if ((self.cur_cmd != spacer) && (self.cur_cmd != relax)) { break; }
        }
        // §1263
        if (self.cur_cmd == make_box) {
            self.begin_box(box_context);
        } else {
            if ((box_context >= leader_flag) && ((self.cur_cmd == hrule) || (self.cur_cmd == vrule))) {
                {
                    self.cur_box = self.scan_rule_spec();
                    self.box_end(box_context);
                }
            } else {
                {
                    {
                        self.dg_mark();
                        if (self.interaction == error_stop_mode) {
                        }
                        if self.file_line_error_style_p {
                            self.print_file_line();
                        } else {
                            self.print_nl(264i32);
                        }
                        self.print(1502i32);
                    }
                    {
                        self.help_ptr = 3i32;
                        self.help_line[crate::ix::U((2i32) as usize)] = 1503i32;
                        self.help_line[crate::ix::U((1i32) as usize)] = 1504i32;
                        self.help_line[crate::ix::U((0i32) as usize)] = 1505i32;
                    }
                    self.back_error();
                }
            }
        }
    }

    /// @<Declare action...
    // §1265
    pub fn package(&mut self, mut c: small_number) {
        let mut h: scaled = 0; // §1265
        let mut p: halfword = 0; // §1265
        let mut d: scaled = 0; // §1265
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        d = __av_eqtb[crate::ix::U(((29910i32) - 1) as usize)].int();
        self.unsave();
        self.save_ptr = (self.save_ptr).wrapping_sub(3i32);
        if (self.cur_list.mode_field == (105i32).wrapping_neg()) {
            self.cur_box = self.hpack(__av_mem[crate::ix::U((self.cur_list.head_field) as usize)].hh_rh(), (*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_add(2i32)) as usize))).int(), (*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_add(1i32)) as usize))).int());
        } else {
            {
                self.cur_box = self.vpackage(__av_mem[crate::ix::U((self.cur_list.head_field) as usize)].hh_rh(), (*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_add(2i32)) as usize))).int(), (*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_add(1i32)) as usize))).int(), d);
                if (c == vtop_code) {
                    // §1266
                    {
                        h = 0i32;
                        p = __av_mem[crate::ix::U(((self.cur_box).wrapping_add(5i32)) as usize)].hh_rh();
                        if (p != null) {
                            if (__av_mem[crate::ix::U((p) as usize)].hh_b0() <= rule_node) {
                                h = __av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int();
                            }
                        }
                        { let __ix1695 = (self.cur_box).wrapping_add(2i32); let __v1696 = ((__av_mem[crate::ix::U(((self.cur_box).wrapping_add(2i32)) as usize)].int()).wrapping_sub(h)).wrapping_add(__av_mem[crate::ix::U(((self.cur_box).wrapping_add(3i32)) as usize)].int()); __av_mem[crate::ix::U((__ix1695) as usize)].set_int(__v1696); }
                        { let __ix1697 = (self.cur_box).wrapping_add(3i32); __av_mem[crate::ix::U((__ix1697) as usize)].set_int(h); }
                    }
                }
            }
        }
        // §1265
        self.pop_nest();
        self.box_end((*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_add(0i32)) as usize))).int());
    }

    /// @<Declare act...
    // §1270
    pub fn norm_min(&mut self, mut h: i32) -> small_number {
        let mut norm_min: small_number = 0;
        if (h <= 0i32) {
            norm_min = 1i32;
        } else {
            if (h >= 63i32) {
                norm_min = 63i32;
            } else {
                norm_min = h;
            }
        }
        norm_min
    }

    /// @<Declare act...
    // §1270
    pub fn new_graf(&mut self, mut indented: bool) {
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if self.bm_rec_on {
            self.flashtex_bm_new_graf(2i32);
        }
        self.cur_list.pg_field = 0i32;
        if ((self.cur_list.mode_field == vmode) || (self.cur_list.head_field != self.cur_list.tail_field)) {
            {
                self.prev_tail = self.cur_list.tail_field;
                { let __ix1698 = self.cur_list.tail_field; let __v1699 = self.new_param_glue(par_skip_code); __av_mem[crate::ix::U((__ix1698) as usize)].set_hh_rh(__v1699); }
                self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
            }
        }
        self.push_nest();
        self.cur_list.mode_field = hmode;
        self.cur_list.aux_field.set_hh_lh(1000i32);
        if (__av_eqtb[crate::ix::U(((29327i32) - 1) as usize)].int() <= 0i32) {
            self.cur_lang = 0i32;
        } else {
            if (__av_eqtb[crate::ix::U(((29327i32) - 1) as usize)].int() > 255i32) {
                self.cur_lang = 0i32;
            } else {
                self.cur_lang = __av_eqtb[crate::ix::U(((29327i32) - 1) as usize)].int();
            }
        }
        { let __v1700 = self.cur_lang; self.cur_list.aux_field.set_hh_rh(__v1700); }
        self.cur_list.pg_field = ((((self.norm_min(__av_eqtb[crate::ix::U(((29328i32) - 1) as usize)].int())).wrapping_mul(64i32)).wrapping_add(self.norm_min(__av_eqtb[crate::ix::U(((29329i32) - 1) as usize)].int()))).wrapping_mul(65536i32)).wrapping_add(self.cur_lang);
        if indented {
            {
                self.cur_list.tail_field = self.new_null_box();
                { let __ix1701 = self.cur_list.head_field; let __v1702 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1701) as usize)].set_hh_rh(__v1702); }
                { let __ix1703 = (self.cur_list.tail_field).wrapping_add(1i32); let __v1704 = __av_eqtb[crate::ix::U(((29903i32) - 1) as usize)].int(); __av_mem[crate::ix::U((__ix1703) as usize)].set_int(__v1704); }
            }
        }
        if (__av_eqtb[crate::ix::U(((every_par_loc) - 1) as usize)].hh_rh() != null) {
            self.begin_token_list(__av_eqtb[crate::ix::U(((every_par_loc) - 1) as usize)].hh_rh(), every_par_text);
        }
        if self.bm_rec_on {
            self.flashtex_bm_new_graf(0i32);
        }
        if (self.nest_ptr == 1i32) {
            self.build_page();
        }
        if self.bm_rec_on {
            self.flashtex_bm_new_graf(1i32);
        }
    }

    /// @<Declare act...
    // §1272
    pub fn indent_in_hmode(&mut self) {
        let mut p: halfword = 0; // §1272
        let mut q: halfword = 0; // §1272
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if (self.cur_chr > 0i32) {
            {
                p = self.new_null_box();
                { let __v1705 = __av_eqtb[crate::ix::U(((29903i32) - 1) as usize)].int(); __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_int(__v1705); }
                if ((self.cur_list.mode_field).wrapping_abs() == hmode) {
                    self.cur_list.aux_field.set_hh_lh(1000i32);
                } else {
                    {
                        q = self.new_noad();
                        __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_rh(sub_box);
                        __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_lh(p);
                        p = q;
                    }
                }
                {
                    self.prev_tail = self.cur_list.tail_field;
                    { let __ix1706 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1706) as usize)].set_hh_rh(p); }
                    self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                }
            }
        }
    }

    /// @<Declare act...
    // §1274
    pub fn head_for_vmode(&mut self) {
        if (self.cur_list.mode_field < 0i32) {
            if (self.cur_cmd != hrule) {
                self.off_save();
            } else {
                {
                    {
                        self.dg_mark();
                        if (self.interaction == error_stop_mode) {
                        }
                        if self.file_line_error_style_p {
                            self.print_file_line();
                        } else {
                            self.print_nl(264i32);
                        }
                        self.print(797i32);
                    }
                    self.print_esc(609i32);
                    self.print(1509i32);
                    {
                        self.help_ptr = 2i32;
                        self.help_line[crate::ix::U((1i32) as usize)] = 1510i32;
                        self.help_line[crate::ix::U((0i32) as usize)] = 1511i32;
                    }
                    self.error();
                }
            }
        } else {
            {
                self.back_input();
                self.cur_tok = self.par_token;
                self.back_input();
                self.cur_input.index_field = inserted;
            }
        }
    }

    /// @<Declare act...
    // §1275
    pub fn end_graf(&mut self) {
        if (self.cur_list.mode_field == hmode) {
            {
                if (self.cur_list.head_field == self.cur_list.tail_field) {
                    self.pop_nest();
                } else {
                    self.line_break(false);
                }
                if (self.cur_list.eTeX_aux_field != null) {
                    {
                        self.flush_list(self.cur_list.eTeX_aux_field);
                        self.cur_list.eTeX_aux_field = null;
                    }
                }
                self.normal_paragraph();
                self.error_count = 0i32;
                if self.bm_rec_on {
                    self.flashtex_bm_end_graf();
                }
            }
        }
    }

    /// @<Declare act...
    // §1278
    pub fn begin_insert_or_adjust(&mut self) {
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        if (self.cur_cmd == vadjust) {
            self.cur_val = 255i32;
        } else {
            {
                self.scan_eight_bit_int();
                if (self.cur_val == 255i32) {
                    {
                        {
                            self.dg_mark();
                            if (self.interaction == error_stop_mode) {
                            }
                            if self.file_line_error_style_p {
                                self.print_file_line();
                            } else {
                                self.print_nl(264i32);
                            }
                            self.print(1512i32);
                        }
                        self.print_esc(337i32);
                        self.print_int(((255i32) as i64));
                        {
                            self.help_ptr = 1i32;
                            self.help_line[crate::ix::U((0i32) as usize)] = 1513i32;
                        }
                        self.error();
                        self.cur_val = 0i32;
                    }
                }
            }
        }
        { let __ix1707 = (self.save_ptr).wrapping_add(0i32); let __v1708 = self.cur_val; self.save_stack[crate::ix::U((__ix1707) as usize)].set_int(__v1708); }
        if ((self.cur_cmd == vadjust) && self.scan_keyword(1514i32)) {
            { let __ix1709 = (self.save_ptr).wrapping_add(1i32); self.save_stack[crate::ix::U((__ix1709) as usize)].set_int(1i32); }
        } else {
            { let __ix1710 = (self.save_ptr).wrapping_add(1i32); self.save_stack[crate::ix::U((__ix1710) as usize)].set_int(0i32); }
        }
        self.save_ptr = (self.save_ptr).wrapping_add(2i32);
        self.new_save_level(insert_group);
        self.scan_left_brace();
        self.normal_paragraph();
        self.push_nest();
        self.cur_list.mode_field = (1i32).wrapping_neg();
        { let __v1711 = __av_eqtb[crate::ix::U(((29935i32) - 1) as usize)].int(); self.cur_list.aux_field.set_int(__v1711); }
    }

    /// @<Declare act...
    // §1280
    pub fn make_mark(&mut self) {
        let mut p: halfword = 0; // §1280
        let mut c: halfword = 0; // §1280
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if (self.cur_chr == 0i32) {
            c = 0i32;
        } else {
            {
                self.scan_register_num();
                c = self.cur_val;
            }
        }
        p = self.scan_toks(false, true);
        p = self.get_node(small_node_size);
        __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_hh_lh(c);
        __av_mem[crate::ix::U((p) as usize)].set_hh_b0(mark_node);
        __av_mem[crate::ix::U((p) as usize)].set_hh_b1(0i32);
        { let __v1712 = self.def_ref; __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_hh_rh(__v1712); }
        { let __ix1713 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1713) as usize)].set_hh_rh(p); }
        self.cur_list.tail_field = p;
    }

    /// @<Declare action...
    // §1282
    pub fn append_penalty(&mut self) {
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        self.scan_int();
        {
            self.prev_tail = self.cur_list.tail_field;
            { let __ix1714 = self.cur_list.tail_field; let __v1715 = self.new_penalty(self.cur_val); __av_mem[crate::ix::U((__ix1714) as usize)].set_hh_rh(__v1715); }
            self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
        }
        if (self.cur_list.mode_field == vmode) {
            self.build_page();
        }
    }

    /// When `delete_last` is called, `cur_chr` is the `type` of node that
    /// will be deleted, if present.
    /// @<Declare action...
    // §1284
    pub fn delete_last(&mut self) {
        let mut p: halfword = 0; // §1284
        let mut q: halfword = 0; // §1284
        let mut r: halfword = 0; // §1284
        let mut fm: bool = false; // §1284
        let mut tx: halfword = 0; // §1284
        let mut m: quarterword = 0; // §1284
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            if ((self.cur_list.mode_field == vmode) && (self.cur_list.tail_field == self.cur_list.head_field)) {
                // §1285
                {
                    if ((self.cur_chr != glue_node) || (self.last_glue != max_halfword)) {
                        {
                            self.you_cant();
                            {
                                self.help_ptr = 2i32;
                                self.help_line[crate::ix::U((1i32) as usize)] = 1497i32;
                                self.help_line[crate::ix::U((0i32) as usize)] = 1515i32;
                            }
                            if (self.cur_chr == kern_node) {
                                self.help_line[crate::ix::U((0i32) as usize)] = 1516i32;
                            } else {
                                if (self.cur_chr != glue_node) {
                                    self.help_line[crate::ix::U((0i32) as usize)] = 1517i32;
                                }
                            }
                            self.error();
                        }
                    }
                }
            } else {
                // §1284
                {
                    tx = self.cur_list.tail_field;
                    if (!(tx >= self.hi_mem_min)) {
                        if ((__av_mem[crate::ix::U((tx) as usize)].hh_b0() == math_node) && (__av_mem[crate::ix::U((tx) as usize)].hh_b1() == end_M_code)) {
                            {
                                r = self.cur_list.head_field;
                                loop {
                                    q = r;
                                    r = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                                    if (r == tx) { break; }
                                }
                                tx = q;
                            }
                        }
                    }
                    if (!(tx >= self.hi_mem_min)) {
                        if (__av_mem[crate::ix::U((tx) as usize)].hh_b0() == self.cur_chr) {
                            {
                                q = self.cur_list.head_field;
                                p = null;
                                loop {
                                    r = p;
                                    p = q;
                                    fm = false;
                                    if (!(q >= self.hi_mem_min)) {
                                        if (__av_mem[crate::ix::U((q) as usize)].hh_b0() == disc_node) {
                                            {
                                                {
                                                    let __for_end_12 = __av_mem[crate::ix::U((q) as usize)].hh_b1();
                                                    m = 1i32;
                                                    while m <= __for_end_12 {
                                                        p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                                                        m = m.wrapping_add(1);
                                                    }
                                                }
                                                if (p == tx) {
                                                    break 'l_exit_f;
                                                }
                                            }
                                        } else {
                                            if ((__av_mem[crate::ix::U((q) as usize)].hh_b0() == math_node) && (__av_mem[crate::ix::U((q) as usize)].hh_b1() == begin_M_code)) {
                                                fm = true;
                                            }
                                        }
                                    }
                                    q = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                                    if (q == tx) { break; }
                                }
                                q = __av_mem[crate::ix::U((tx) as usize)].hh_rh();
                                __av_mem[crate::ix::U((p) as usize)].set_hh_rh(q);
                                __av_mem[crate::ix::U((tx) as usize)].set_hh_rh(null);
                                if (q == null) {
                                    if fm {
                                        self.confusion(1495i32);
                                    } else {
                                        self.cur_list.tail_field = p;
                                    }
                                } else {
                                    if fm {
                                        {
                                            self.cur_list.tail_field = r;
                                            __av_mem[crate::ix::U((r) as usize)].set_hh_rh(null);
                                            self.flush_node_list(p);
                                        }
                                    }
                                }
                                self.flush_node_list(tx);
                            }
                        }
                    }
                }
            }
        }
    }

    /// @<Declare act...
    // §1289
    pub fn unpackage(&mut self) {
        let mut p: halfword = 0; // §1289
        let mut r: halfword = 0; // §1289
        let mut c: i32 = 0; // §1289
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            'l_done_f: {
                if (self.cur_chr > copy_code) {
                    // §1864
                    {
                        { let __ix1716 = self.cur_list.tail_field; let __v1717 = (*self.disc_ptr.at::<3>(crate::ix::U(((self.cur_chr) - 1) as usize))); __av_mem[crate::ix::U((__ix1716) as usize)].set_hh_rh(__v1717); }
                        self.disc_ptr[crate::ix::U(((self.cur_chr) - 1) as usize)] = null;
                        break 'l_done_f;
                    }
                }
                // §1289
                c = self.cur_chr;
                self.scan_register_num();
                {
                    if self.bm_rec_on {
                        self.flashtex_bm_box(self.cur_val);
                    }
                    if (self.cur_val < 256i32) {
                        p = __av_eqtb[crate::ix::U((((box_base).wrapping_add(self.cur_val)) - 1) as usize)].hh_rh();
                    } else {
                        {
                            self.find_sa_element(box_val, self.cur_val, false);
                            if (self.cur_ptr == null) {
                                p = null;
                            } else {
                                p = __av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(1i32)) as usize)].hh_rh();
                            }
                        }
                    }
                }
                if (p == null) {
                    break 'l_exit_f;
                }
                if ((((self.cur_list.mode_field).wrapping_abs() == mmode) || (((self.cur_list.mode_field).wrapping_abs() == vmode) && (__av_mem[crate::ix::U((p) as usize)].hh_b0() != vlist_node))) || (((self.cur_list.mode_field).wrapping_abs() == hmode) && (__av_mem[crate::ix::U((p) as usize)].hh_b0() != hlist_node))) {
                    {
                        {
                            self.dg_mark();
                            if (self.interaction == error_stop_mode) {
                            }
                            if self.file_line_error_style_p {
                                self.print_file_line();
                            } else {
                                self.print_nl(264i32);
                            }
                            self.print(1525i32);
                        }
                        {
                            self.help_ptr = 3i32;
                            self.help_line[crate::ix::U((2i32) as usize)] = 1526i32;
                            self.help_line[crate::ix::U((1i32) as usize)] = 1527i32;
                            self.help_line[crate::ix::U((0i32) as usize)] = 1528i32;
                        }
                        self.error();
                        break 'l_exit_f;
                    }
                }
                if (c == copy_code) {
                    {
                        { let __ix1718 = self.cur_list.tail_field; let __v1719 = self.copy_node_list(__av_mem[crate::ix::U(((p).wrapping_add(5i32)) as usize)].hh_rh()); __av_mem[crate::ix::U((__ix1718) as usize)].set_hh_rh(__v1719); }
                        if self.bm_rec_on {
                            self.flashtex_bm_box_use(self.cur_val, 7i32);
                        }
                    }
                } else {
                    {
                        { let __ix1720 = self.cur_list.tail_field; let __v1721 = __av_mem[crate::ix::U(((p).wrapping_add(5i32)) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1720) as usize)].set_hh_rh(__v1721); }
                        if (self.cur_val < 256i32) {
                            { let __ix1722 = (box_base).wrapping_add(self.cur_val); __av_eqtb[crate::ix::U(((__ix1722) - 1) as usize)].set_hh_rh(null); }
                        } else {
                            {
                                self.find_sa_element(box_val, self.cur_val, false);
                                if (self.cur_ptr != null) {
                                    {
                                        { let __ix1723 = (self.cur_ptr).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1723) as usize)].set_hh_rh(null); }
                                        { let __ix1724 = (self.cur_ptr).wrapping_add(1i32); let __v1725 = (__av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(1i32)) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1724) as usize)].set_hh_lh(__v1725); }
                                        self.delete_sa_ref(self.cur_ptr);
                                    }
                                }
                            }
                        }
                        if self.bm_rec_on {
                            self.flashtex_bm_box_use(self.cur_val, 6i32);
                        }
                        self.free_node(p, box_node_size);
                    }
                }
            }
            while (__av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh() != null) {
                {
                    r = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                    if ((!(r >= self.hi_mem_min)) && (__av_mem[crate::ix::U((r) as usize)].hh_b0() == margin_kern_node)) {
                        {
                            { let __ix1726 = self.cur_list.tail_field; let __v1727 = __av_mem[crate::ix::U((r) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1726) as usize)].set_hh_rh(__v1727); }
                            {
                                { let __ix1728 = __av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].hh_lh(); let __v1729 = self.avail; __av_mem[crate::ix::U((__ix1728) as usize)].set_hh_rh(__v1729); }
                                self.avail = __av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].hh_lh();
                            }
                            self.free_node(r, margin_kern_node_size);
                        }
                    }
                    self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                }
            }
        }
    }

    /// @<Declare act...
    // §1292
    pub fn append_italic_correction(&mut self) {
        let mut p: halfword = 0; // §1292
        let mut f: internal_font_number = 0; // §1292
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            if (self.cur_list.tail_field != self.cur_list.head_field) {
                {
                    if (self.cur_list.tail_field >= self.hi_mem_min) {
                        p = self.cur_list.tail_field;
                    } else {
                        if (__av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_b0() == ligature_node) {
                            p = (self.cur_list.tail_field).wrapping_add(1i32);
                        } else {
                            break 'l_exit_f;
                        }
                    }
                    f = __av_mem[crate::ix::U((p) as usize)].hh_b0();
                    {
                        self.prev_tail = self.cur_list.tail_field;
                        { let __ix1730 = self.cur_list.tail_field; let __v1731 = { let __a1732_0 = { let __s1734 = (((*self.italic_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(({ let __s1733 = (((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(self.effective_char(true, f, __av_mem[crate::ix::U((p) as usize)].hh_b1()))) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1733))) }.qqqq_b2() / 4i32))) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1734))) }.int(); self.new_kern(__a1732_0) }; __av_mem[crate::ix::U((__ix1730) as usize)].set_hh_rh(__v1731); }
                        self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                    }
                    { let __ix1735 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1735) as usize)].set_hh_b1(explicit); }
                }
            }
        }
    }

    /// The space factor does not change when we append a discretionary node,
    /// but it starts out as 1000 in the subsidiary lists.
    /// @<Declare act...
    // §1296
    pub fn append_discretionary(&mut self) {
        let mut c: i32 = 0; // §1296
        let mut app_kern: halfword = 0; // §1296
        let mut pre_kern: halfword = 0; // §1296
        let mut p: halfword = 0; // §1296
        let mut c_node: halfword = 0; // §1296
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        {
            self.prev_tail = self.cur_list.tail_field;
            { let __ix1736 = self.cur_list.tail_field; let __v1737 = self.new_disc(); __av_mem[crate::ix::U((__ix1736) as usize)].set_hh_rh(__v1737); }
            self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
        }
        if (self.cur_chr == 1i32) {
            {
                c = (*self.hyphen_char.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U(((cur_font_loc) - 1) as usize)].hh_rh()) as usize)));
                if (c >= 0i32) {
                    if (c < 256i32) {
                        {
                            pre_kern = self.get_auto_kern(__av_eqtb[crate::ix::U(((cur_font_loc) - 1) as usize)].hh_rh(), non_char, c);
                            app_kern = self.get_auto_kern(__av_eqtb[crate::ix::U(((cur_font_loc) - 1) as usize)].hh_rh(), c, non_char);
                            c_node = self.new_character(__av_eqtb[crate::ix::U(((cur_font_loc) - 1) as usize)].hh_rh(), c);
                            if ((app_kern == null) && (pre_kern == null)) {
                                { let __ix1738 = (self.cur_list.tail_field).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1738) as usize)].set_hh_lh(c_node); }
                            } else {
                                {
                                    if (pre_kern == null) {
                                        { let __ix1739 = (self.cur_list.tail_field).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1739) as usize)].set_hh_lh(c_node); }
                                    } else {
                                        {
                                            { let __ix1740 = (self.cur_list.tail_field).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1740) as usize)].set_hh_lh(pre_kern); }
                                            __av_mem[crate::ix::U((pre_kern) as usize)].set_hh_rh(c_node);
                                        }
                                    }
                                    if (app_kern != null) {
                                        __av_mem[crate::ix::U((c_node) as usize)].set_hh_rh(app_kern);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        } else {
            {
                self.save_ptr = (self.save_ptr).wrapping_add(1i32);
                { let __ix1741 = (self.save_ptr).wrapping_sub(1i32); self.save_stack[crate::ix::U((__ix1741) as usize)].set_int(0i32); }
                self.new_save_level(disc_group);
                self.scan_left_brace();
                self.push_nest();
                self.cur_list.mode_field = (105i32).wrapping_neg();
                self.cur_list.aux_field.set_hh_lh(1000i32);
            }
        }
    }

    /// @<Declare act...
    // §1298
    pub fn build_discretionary(&mut self) {
        let mut p: halfword = 0; // §1298
        let mut q: halfword = 0; // §1298
        let mut n: i32 = 0; // §1298
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            'l_done_f: {
                self.unsave();
                // §1300
                q = self.cur_list.head_field;
                p = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                n = 0i32;
                while (p != null) {
                    {
                        if (!(p >= self.hi_mem_min)) {
                            if (__av_mem[crate::ix::U((p) as usize)].hh_b0() > rule_node) {
                                if (__av_mem[crate::ix::U((p) as usize)].hh_b0() != kern_node) {
                                    if (__av_mem[crate::ix::U((p) as usize)].hh_b0() != ligature_node) {
                                        {
                                            {
                                                self.dg_mark();
                                                if (self.interaction == error_stop_mode) {
                                                }
                                                if self.file_line_error_style_p {
                                                    self.print_file_line();
                                                } else {
                                                    self.print_nl(264i32);
                                                }
                                                self.print(1535i32);
                                            }
                                            {
                                                self.help_ptr = 1i32;
                                                self.help_line[crate::ix::U((0i32) as usize)] = 1536i32;
                                            }
                                            self.error();
                                            self.begin_diagnostic();
                                            self.print_nl(1537i32);
                                            self.show_box(p);
                                            self.end_diagnostic(true);
                                            self.flush_node_list(p);
                                            __av_mem[crate::ix::U((q) as usize)].set_hh_rh(null);
                                            break 'l_done_f;
                                        }
                                    }
                                }
                            }
                        }
                        q = p;
                        p = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                        n = (n).wrapping_add(1i32);
                    }
                }
            }
            // §1298
            p = __av_mem[crate::ix::U((self.cur_list.head_field) as usize)].hh_rh();
            self.pop_nest();
            match (*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_sub(1i32)) as usize))).int() {
                0 => {
                    { let __ix1742 = (self.cur_list.tail_field).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1742) as usize)].set_hh_lh(p); }
                }
                1 => {
                    { let __ix1743 = (self.cur_list.tail_field).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1743) as usize)].set_hh_rh(p); }
                }
                2 => {
                    // §1299
                    {
                        if ((n > 0i32) && ((self.cur_list.mode_field).wrapping_abs() == mmode)) {
                            {
                                {
                                    self.dg_mark();
                                    if (self.interaction == error_stop_mode) {
                                    }
                                    if self.file_line_error_style_p {
                                        self.print_file_line();
                                    } else {
                                        self.print_nl(264i32);
                                    }
                                    self.print(1529i32);
                                }
                                self.print_esc(358i32);
                                {
                                    self.help_ptr = 2i32;
                                    self.help_line[crate::ix::U((1i32) as usize)] = 1530i32;
                                    self.help_line[crate::ix::U((0i32) as usize)] = 1531i32;
                                }
                                self.flush_node_list(p);
                                n = 0i32;
                                self.error();
                            }
                        } else {
                            { let __ix1744 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1744) as usize)].set_hh_rh(p); }
                        }
                        if (n <= max_quarterword) {
                            { let __ix1745 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1745) as usize)].set_hh_b1(n); }
                        } else {
                            {
                                {
                                    self.dg_mark();
                                    if (self.interaction == error_stop_mode) {
                                    }
                                    if self.file_line_error_style_p {
                                        self.print_file_line();
                                    } else {
                                        self.print_nl(264i32);
                                    }
                                    self.print(1532i32);
                                }
                                {
                                    self.help_ptr = 2i32;
                                    self.help_line[crate::ix::U((1i32) as usize)] = 1533i32;
                                    self.help_line[crate::ix::U((0i32) as usize)] = 1534i32;
                                }
                                self.error();
                            }
                        }
                        if (n > 0i32) {
                            self.cur_list.tail_field = q;
                        }
                        self.save_ptr = (self.save_ptr).wrapping_sub(1i32);
                        break 'l_exit_f;
                    }
                }
                _ => {}
            }
            // §1298
            { let __ix1746 = (self.save_ptr).wrapping_sub(1i32); let __v1747 = ((*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_sub(1i32)) as usize))).int()).wrapping_add(1i32); self.save_stack[crate::ix::U((__ix1746) as usize)].set_int(__v1747); }
            self.new_save_level(disc_group);
            self.scan_left_brace();
            self.push_nest();
            self.cur_list.mode_field = (105i32).wrapping_neg();
            self.cur_list.aux_field.set_hh_lh(1000i32);
        }
    }

    /// The positioning of accents is straightforward but tedious. Given an accent
    /// of width `a`, designed for characters of height `x` and slant `s`;
    /// and given a character of width `w`, height `h`, and slant `t`: We will shift
    /// the accent down by `x-h`, and we will insert kern nodes that have the effect of
    /// centering the accent over the character and shifting the accent to the
    /// right by $\delta={1\over2}(w-a)+h\cdot t-x\cdot s$.  If either character is
    /// absent from the font, we will simply use the other, without shifting.
    /// @<Declare act...
    // §1302
    pub fn make_accent(&mut self) {
        let mut s: f64 = 0.0; // §1302
        let mut t: f64 = 0.0; // §1302
        let mut p: halfword = 0; // §1302
        let mut q: halfword = 0; // §1302
        let mut r: halfword = 0; // §1302
        let mut f: internal_font_number = 0; // §1302
        let mut a: scaled = 0; // §1302
        let mut h: scaled = 0; // §1302
        let mut x: scaled = 0; // §1302
        let mut w: scaled = 0; // §1302
        let mut delta: scaled = 0; // §1302
        let mut i: four_quarters = four_quarters::default(); // §1302
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        self.scan_char_num();
        f = __av_eqtb[crate::ix::U(((cur_font_loc) - 1) as usize)].hh_rh();
        p = self.new_character(f, self.cur_val);
        if (p != null) {
            {
                x = (*self.font_info.at::<8000001>(crate::ix::U(((x_height_code).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((f) as usize))))) as usize))).int();
                s = ((((*self.font_info.at::<8000001>(crate::ix::U(((slant_code).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((f) as usize))))) as usize))).int()) as f64) / 65536.0f64);
                a = { let __s1749 = (((*self.width_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add({ let __s1748 = (((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(self.effective_char(true, f, __av_mem[crate::ix::U((p) as usize)].hh_b1()))) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1748))) }.qqqq_b0())) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1749))) }.int();
                self.do_assignments();
                // §1303
                q = null;
                f = __av_eqtb[crate::ix::U(((cur_font_loc) - 1) as usize)].hh_rh();
                if (((self.cur_cmd == letter) || (self.cur_cmd == other_char)) || (self.cur_cmd == char_given)) {
                    q = self.new_character(f, self.cur_chr);
                } else {
                    if (self.cur_cmd == char_num) {
                        {
                            self.scan_char_num();
                            q = self.new_character(f, self.cur_val);
                        }
                    } else {
                        self.back_input();
                    }
                }
                // §1302
                if (q != null) {
                    // §1304
                    {
                        t = ((((*self.font_info.at::<8000001>(crate::ix::U(((slant_code).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((f) as usize))))) as usize))).int()) as f64) / 65536.0f64);
                        i = { let __s1750 = (((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(self.effective_char(true, f, __av_mem[crate::ix::U((q) as usize)].hh_b1()))) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1750))) }.qqqq();
                        w = (*self.font_info.at::<8000001>(crate::ix::U((((*self.width_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(i.b0())) as usize))).int();
                        h = (*self.font_info.at::<8000001>(crate::ix::U((((*self.height_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add((i.b1() / 16i32))) as usize))).int();
                        if (h != x) {
                            {
                                p = self.hpack(p, 0i32, additional);
                                __av_mem[crate::ix::U(((p).wrapping_add(4i32)) as usize)].set_int((x).wrapping_sub(h));
                            }
                        }
                        delta = crate::system::pas_round(((((((w).wrapping_sub(a)) as f64) / 2.0f64) + (((h) as f64) * t)) - (((x) as f64) * s)));
                        r = self.new_kern(delta);
                        __av_mem[crate::ix::U((r) as usize)].set_hh_b1(acc_kern);
                        { let __ix1751 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1751) as usize)].set_hh_rh(r); }
                        __av_mem[crate::ix::U((r) as usize)].set_hh_rh(p);
                        self.cur_list.tail_field = self.new_kern(((a).wrapping_neg()).wrapping_sub(delta));
                        { let __ix1752 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1752) as usize)].set_hh_b1(acc_kern); }
                        { let __v1753 = self.cur_list.tail_field; __av_mem[crate::ix::U((p) as usize)].set_hh_rh(__v1753); }
                        p = q;
                    }
                }
                // §1302
                { let __ix1754 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1754) as usize)].set_hh_rh(p); }
                self.cur_list.tail_field = p;
                self.cur_list.aux_field.set_hh_lh(1000i32);
            }
        }
    }

}
