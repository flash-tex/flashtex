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
    /// The program begins with a normal \PASCAL\ program heading, whose
    /// components will be filled in later, using the conventions of \.{WEB}.
    /// For example, the portion of the program called `\X\glob:Global
    /// variables\X' below will be replaced by a sequence of variable declarations
    /// that starts in $\section\glob$ of this documentation. In this way, we are able
    /// to define each individual global variable when we are prepared to
    /// understand what it means; we do not have to define all of the globals at
    /// once.  Cross references in $\section\glob$, where it says ``See also
    /// sections \gglob, \dots,'' also make it possible to look at the set of
    /// all global variables, if desired.  Similar remarks apply to the other
    /// portions of the program heading.
    /// Actually the heading shown here is not quite normal: The `program` line
    /// does not mention any `output` file, because \ph\ would ask the \TeX\ user
    /// to specify a file name if `output` were specified here.
    /// ...
    // §4
    pub fn initialize(&mut self) {
        let mut i: i32 = 0; // §19
        let mut k: i32 = 0; // §181
        let mut z: hyph_pointer = 0; // §1105
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        // §1881
        self.obj_tab.alloc_len(((inf_obj_tab_size) as usize) + 1);
        self.pdf_mem.alloc_len(((inf_pdf_mem_size) as usize) + 1);
        self.dest_names
            .alloc_len(((inf_dest_names_size) as usize) + 1);
        self.pdf_op_buf.alloc_len(((pdf_op_buf_size) as usize) + 1);
        self.pdf_os_buf
            .alloc_len(((inf_pdf_os_buf_size) as usize) + 1);
        self.pdf_os_objnum
            .alloc_len(((pdf_os_max_objs) as usize) + 1);
        self.pdf_os_objoff
            .alloc_len(((pdf_os_max_objs) as usize) + 1);
        self.pdf_char_used.alloc_len(((font_max) as usize) + 1);
        self.pdf_font_size.alloc_len(((font_max) as usize) + 1);
        self.pdf_font_num.alloc_len(((font_max) as usize) + 1);
        self.pdf_font_map.alloc_len(((font_max) as usize) + 1);
        self.pdf_font_type.alloc_len(((font_max) as usize) + 1);
        self.pdf_font_attr.alloc_len(((font_max) as usize) + 1);
        self.pdf_font_blink.alloc_len(((font_max) as usize) + 1);
        self.pdf_font_elink.alloc_len(((font_max) as usize) + 1);
        self.pdf_font_has_space_char
            .alloc_len(((font_max) as usize) + 1);
        self.pdf_font_stretch.alloc_len(((font_max) as usize) + 1);
        self.pdf_font_shrink.alloc_len(((font_max) as usize) + 1);
        self.pdf_font_step.alloc_len(((font_max) as usize) + 1);
        self.pdf_font_expand_ratio
            .alloc_len(((font_max) as usize) + 1);
        self.pdf_font_auto_expand
            .alloc_len(((font_max) as usize) + 1);
        self.pdf_font_lp_base.alloc_len(((font_max) as usize) + 1);
        self.pdf_font_rp_base.alloc_len(((font_max) as usize) + 1);
        self.pdf_font_ef_base.alloc_len(((font_max) as usize) + 1);
        self.pdf_font_kn_bs_base
            .alloc_len(((font_max) as usize) + 1);
        self.pdf_font_st_bs_base
            .alloc_len(((font_max) as usize) + 1);
        self.pdf_font_sh_bs_base
            .alloc_len(((font_max) as usize) + 1);
        self.pdf_font_kn_bc_base
            .alloc_len(((font_max) as usize) + 1);
        self.pdf_font_kn_ac_base
            .alloc_len(((font_max) as usize) + 1);
        self.vf_packet_base.alloc_len(((font_max) as usize) + 1);
        self.vf_default_font.alloc_len(((font_max) as usize) + 1);
        self.vf_local_font_num.alloc_len(((font_max) as usize) + 1);
        self.vf_e_fnts.alloc_len(((font_max) as usize) + 1);
        self.vf_i_fnts.alloc_len(((font_max) as usize) + 1);
        self.pdf_font_nobuiltin_tounicode
            .alloc_len(((font_max) as usize) + 1);
        {
            let __for_end_2 = font_max;
            i = font_base;
            while i <= __for_end_2 {
                {
                    {
                        let __for_end_5 = 31i32;
                        k = 0i32;
                        while k <= __for_end_5 {
                            self.pdf_char_used[crate::ix::U((i) as usize)]
                                [crate::ix::U((k) as usize)] = 0i32;
                            k = k.wrapping_add(1);
                        }
                    }
                    self.pdf_font_size[crate::ix::U((i) as usize)] = 0i32;
                    self.pdf_font_num[crate::ix::U((i) as usize)] = 0i32;
                    self.pdf_font_map[crate::ix::U((i) as usize)] = 0i32;
                    self.pdf_font_type[crate::ix::U((i) as usize)] = new_font_type;
                    self.pdf_font_attr[crate::ix::U((i) as usize)] = 345i32;
                    self.pdf_font_blink[crate::ix::U((i) as usize)] = null_font;
                    self.pdf_font_elink[crate::ix::U((i) as usize)] = null_font;
                    {
                        let __v0 = false;
                        self.pdf_font_has_space_char[crate::ix::U((i) as usize)] = __v0;
                    }
                    self.pdf_font_stretch[crate::ix::U((i) as usize)] = null_font;
                    self.pdf_font_shrink[crate::ix::U((i) as usize)] = null_font;
                    self.pdf_font_step[crate::ix::U((i) as usize)] = 0i32;
                    self.pdf_font_expand_ratio[crate::ix::U((i) as usize)] = 0i32;
                    {
                        let __v1 = false;
                        self.pdf_font_auto_expand[crate::ix::U((i) as usize)] = __v1;
                    }
                    self.pdf_font_lp_base[crate::ix::U((i) as usize)] = 0i32;
                    self.pdf_font_rp_base[crate::ix::U((i) as usize)] = 0i32;
                    self.pdf_font_ef_base[crate::ix::U((i) as usize)] = 0i32;
                    self.pdf_font_kn_bs_base[crate::ix::U((i) as usize)] = 0i32;
                    self.pdf_font_st_bs_base[crate::ix::U((i) as usize)] = 0i32;
                    self.pdf_font_sh_bs_base[crate::ix::U((i) as usize)] = 0i32;
                    self.pdf_font_kn_bc_base[crate::ix::U((i) as usize)] = 0i32;
                    self.pdf_font_kn_ac_base[crate::ix::U((i) as usize)] = 0i32;
                    {
                        let __v2 = false;
                        self.pdf_font_nobuiltin_tounicode[crate::ix::U((i) as usize)] = __v2;
                    }
                }
                i = i.wrapping_add(1);
            }
        }
        // §21
        self.xchr[crate::ix::U((32i32) as usize)] = b' ';
        self.xchr[crate::ix::U((33i32) as usize)] = b'!';
        self.xchr[crate::ix::U((34i32) as usize)] = b'"';
        self.xchr[crate::ix::U((35i32) as usize)] = b'#';
        self.xchr[crate::ix::U((36i32) as usize)] = b'$';
        self.xchr[crate::ix::U((37i32) as usize)] = b'%';
        self.xchr[crate::ix::U((38i32) as usize)] = b'&';
        self.xchr[crate::ix::U((39i32) as usize)] = b'\'';
        self.xchr[crate::ix::U((40i32) as usize)] = b'(';
        self.xchr[crate::ix::U((41i32) as usize)] = b')';
        self.xchr[crate::ix::U((42i32) as usize)] = b'*';
        self.xchr[crate::ix::U((43i32) as usize)] = b'+';
        self.xchr[crate::ix::U((44i32) as usize)] = b',';
        self.xchr[crate::ix::U((45i32) as usize)] = b'-';
        self.xchr[crate::ix::U((46i32) as usize)] = b'.';
        self.xchr[crate::ix::U((47i32) as usize)] = b'/';
        self.xchr[crate::ix::U((48i32) as usize)] = b'0';
        self.xchr[crate::ix::U((49i32) as usize)] = b'1';
        self.xchr[crate::ix::U((50i32) as usize)] = b'2';
        self.xchr[crate::ix::U((51i32) as usize)] = b'3';
        self.xchr[crate::ix::U((52i32) as usize)] = b'4';
        self.xchr[crate::ix::U((53i32) as usize)] = b'5';
        self.xchr[crate::ix::U((54i32) as usize)] = b'6';
        self.xchr[crate::ix::U((55i32) as usize)] = b'7';
        self.xchr[crate::ix::U((56i32) as usize)] = b'8';
        self.xchr[crate::ix::U((57i32) as usize)] = b'9';
        self.xchr[crate::ix::U((58i32) as usize)] = b':';
        self.xchr[crate::ix::U((59i32) as usize)] = b';';
        self.xchr[crate::ix::U((60i32) as usize)] = b'<';
        self.xchr[crate::ix::U((61i32) as usize)] = b'=';
        self.xchr[crate::ix::U((62i32) as usize)] = b'>';
        self.xchr[crate::ix::U((63i32) as usize)] = b'?';
        self.xchr[crate::ix::U((64i32) as usize)] = b'@';
        self.xchr[crate::ix::U((65i32) as usize)] = b'A';
        self.xchr[crate::ix::U((66i32) as usize)] = b'B';
        self.xchr[crate::ix::U((67i32) as usize)] = b'C';
        self.xchr[crate::ix::U((68i32) as usize)] = b'D';
        self.xchr[crate::ix::U((69i32) as usize)] = b'E';
        self.xchr[crate::ix::U((70i32) as usize)] = b'F';
        self.xchr[crate::ix::U((71i32) as usize)] = b'G';
        self.xchr[crate::ix::U((72i32) as usize)] = b'H';
        self.xchr[crate::ix::U((73i32) as usize)] = b'I';
        self.xchr[crate::ix::U((74i32) as usize)] = b'J';
        self.xchr[crate::ix::U((75i32) as usize)] = b'K';
        self.xchr[crate::ix::U((76i32) as usize)] = b'L';
        self.xchr[crate::ix::U((77i32) as usize)] = b'M';
        self.xchr[crate::ix::U((78i32) as usize)] = b'N';
        self.xchr[crate::ix::U((79i32) as usize)] = b'O';
        self.xchr[crate::ix::U((80i32) as usize)] = b'P';
        self.xchr[crate::ix::U((81i32) as usize)] = b'Q';
        self.xchr[crate::ix::U((82i32) as usize)] = b'R';
        self.xchr[crate::ix::U((83i32) as usize)] = b'S';
        self.xchr[crate::ix::U((84i32) as usize)] = b'T';
        self.xchr[crate::ix::U((85i32) as usize)] = b'U';
        self.xchr[crate::ix::U((86i32) as usize)] = b'V';
        self.xchr[crate::ix::U((87i32) as usize)] = b'W';
        self.xchr[crate::ix::U((88i32) as usize)] = b'X';
        self.xchr[crate::ix::U((89i32) as usize)] = b'Y';
        self.xchr[crate::ix::U((90i32) as usize)] = b'Z';
        self.xchr[crate::ix::U((91i32) as usize)] = b'[';
        self.xchr[crate::ix::U((92i32) as usize)] = b'\\';
        self.xchr[crate::ix::U((93i32) as usize)] = b']';
        self.xchr[crate::ix::U((94i32) as usize)] = b'^';
        self.xchr[crate::ix::U((95i32) as usize)] = b'_';
        self.xchr[crate::ix::U((96i32) as usize)] = b'`';
        self.xchr[crate::ix::U((97i32) as usize)] = b'a';
        self.xchr[crate::ix::U((98i32) as usize)] = b'b';
        self.xchr[crate::ix::U((99i32) as usize)] = b'c';
        self.xchr[crate::ix::U((100i32) as usize)] = b'd';
        self.xchr[crate::ix::U((101i32) as usize)] = b'e';
        self.xchr[crate::ix::U((102i32) as usize)] = b'f';
        self.xchr[crate::ix::U((103i32) as usize)] = b'g';
        self.xchr[crate::ix::U((104i32) as usize)] = b'h';
        self.xchr[crate::ix::U((105i32) as usize)] = b'i';
        self.xchr[crate::ix::U((106i32) as usize)] = b'j';
        self.xchr[crate::ix::U((107i32) as usize)] = b'k';
        self.xchr[crate::ix::U((108i32) as usize)] = b'l';
        self.xchr[crate::ix::U((109i32) as usize)] = b'm';
        self.xchr[crate::ix::U((110i32) as usize)] = b'n';
        self.xchr[crate::ix::U((111i32) as usize)] = b'o';
        self.xchr[crate::ix::U((112i32) as usize)] = b'p';
        self.xchr[crate::ix::U((113i32) as usize)] = b'q';
        self.xchr[crate::ix::U((114i32) as usize)] = b'r';
        self.xchr[crate::ix::U((115i32) as usize)] = b's';
        self.xchr[crate::ix::U((116i32) as usize)] = b't';
        self.xchr[crate::ix::U((117i32) as usize)] = b'u';
        self.xchr[crate::ix::U((118i32) as usize)] = b'v';
        self.xchr[crate::ix::U((119i32) as usize)] = b'w';
        self.xchr[crate::ix::U((120i32) as usize)] = b'x';
        self.xchr[crate::ix::U((121i32) as usize)] = b'y';
        self.xchr[crate::ix::U((122i32) as usize)] = b'z';
        self.xchr[crate::ix::U((123i32) as usize)] = b'{';
        self.xchr[crate::ix::U((124i32) as usize)] = b'|';
        self.xchr[crate::ix::U((125i32) as usize)] = b'}';
        self.xchr[crate::ix::U((126i32) as usize)] = b'~';
        // §23
        {
            let __for_end_2 = 31i32;
            i = 0i32;
            while i <= __for_end_2 {
                self.xchr[crate::ix::U((i) as usize)] = ((i) as u8);
                i = i.wrapping_add(1);
            }
        }
        {
            let __for_end_2 = 255i32;
            i = 127i32;
            while i <= __for_end_2 {
                self.xchr[crate::ix::U((i) as usize)] = ((i) as u8);
                i = i.wrapping_add(1);
            }
        }
        {
            let __for_end_2 = 255i32;
            i = 0i32;
            while i <= __for_end_2 {
                self.mubyte_read[crate::ix::U((i) as usize)] = null;
                i = i.wrapping_add(1);
            }
        }
        {
            let __for_end_2 = 255i32;
            i = 0i32;
            while i <= __for_end_2 {
                self.mubyte_write[crate::ix::U((i) as usize)] = 0i32;
                i = i.wrapping_add(1);
            }
        }
        {
            let __for_end_2 = 127i32;
            i = 0i32;
            while i <= __for_end_2 {
                self.mubyte_cswrite[crate::ix::U((i) as usize)] = null;
                i = i.wrapping_add(1);
            }
        }
        self.mubyte_keep = 0i32;
        self.mubyte_start = false;
        self.write_noexpanding = false;
        self.cs_converting = false;
        self.special_printing = false;
        self.message_printing = false;
        self.no_convert = false;
        self.active_noconvert = false;
        // §24
        {
            let __for_end_2 = last_text_char;
            i = first_text_char;
            while i <= __for_end_2 {
                self.xord[crate::ix::U(((i) as u8) as usize)] = invalid_code;
                i = i.wrapping_add(1);
            }
        }
        {
            let __for_end_2 = 255i32;
            i = 128i32;
            while i <= __for_end_2 {
                self.xord[crate::ix::U((self.xchr[crate::ix::U((i) as usize)]) as usize)] = i;
                i = i.wrapping_add(1);
            }
        }
        {
            let __for_end_2 = 126i32;
            i = 0i32;
            while i <= __for_end_2 {
                self.xord[crate::ix::U((self.xchr[crate::ix::U((i) as usize)]) as usize)] = i;
                i = i.wrapping_add(1);
            }
        }
        {
            let __for_end_2 = 255i32;
            i = 0i32;
            while i <= __for_end_2 {
                {
                    let __v3 = ((self.eight_bit_p || ((i >= 32i32) && (i <= 126i32))) as i32);
                    self.xprn[crate::ix::U((i) as usize)] = __v3;
                }
                i = i.wrapping_add(1);
            }
        }
        if self.translate_filename_p {
            self.read_tcx_file();
        }
        // §74
        if (self.interaction_option == unspecified_mode) {
            self.interaction = error_stop_mode;
        } else {
            self.interaction = self.interaction_option;
        }
        // §77
        self.deletions_allowed = true;
        self.set_box_allowed = true;
        self.error_count = 0i32;
        // §80
        self.help_ptr = 0i32;
        self.use_err_help = false;
        // §97
        self.interrupt = 0i32;
        self.OK_to_interrupt = true;
        // §118
        self.two_to_the[crate::ix::U((0i32) as usize)] = 1i32;
        {
            let __for_end_2 = 30i32;
            k = 1i32;
            while k <= __for_end_2 {
                {
                    let __v4 = (2i32).wrapping_mul(
                        (*self
                            .two_to_the
                            .at::<31>(crate::ix::U(((k).wrapping_sub(1i32)) as usize))),
                    );
                    self.two_to_the[crate::ix::U((k) as usize)] = __v4;
                }
                k = k.wrapping_add(1);
            }
        }
        self.spec_log[crate::ix::U(((1i32) - 1) as usize)] = 93032640i32;
        self.spec_log[crate::ix::U(((2i32) - 1) as usize)] = 38612034i32;
        self.spec_log[crate::ix::U(((3i32) - 1) as usize)] = 17922280i32;
        self.spec_log[crate::ix::U(((4i32) - 1) as usize)] = 8662214i32;
        self.spec_log[crate::ix::U(((5i32) - 1) as usize)] = 4261238i32;
        self.spec_log[crate::ix::U(((6i32) - 1) as usize)] = 2113709i32;
        self.spec_log[crate::ix::U(((7i32) - 1) as usize)] = 1052693i32;
        self.spec_log[crate::ix::U(((8i32) - 1) as usize)] = 525315i32;
        self.spec_log[crate::ix::U(((9i32) - 1) as usize)] = 262400i32;
        self.spec_log[crate::ix::U(((10i32) - 1) as usize)] = 131136i32;
        self.spec_log[crate::ix::U(((11i32) - 1) as usize)] = 65552i32;
        self.spec_log[crate::ix::U(((12i32) - 1) as usize)] = 32772i32;
        self.spec_log[crate::ix::U(((13i32) - 1) as usize)] = 16385i32;
        {
            let __for_end_2 = 27i32;
            k = 14i32;
            while k <= __for_end_2 {
                {
                    let __v5 = (*self
                        .two_to_the
                        .at::<31>(crate::ix::U(((27i32).wrapping_sub(k)) as usize)));
                    self.spec_log[crate::ix::U(((k) - 1) as usize)] = __v5;
                }
                k = k.wrapping_add(1);
            }
        }
        self.spec_log[crate::ix::U(((28i32) - 1) as usize)] = 1i32;
        // §233
        self.nest_ptr = 0i32;
        self.max_nest_stack = 0i32;
        self.pk_nest_stack = 0i32;
        self.cur_list.mode_field = vmode;
        self.cur_list.head_field = contrib_head;
        self.cur_list.tail_field = contrib_head;
        self.cur_list.eTeX_aux_field = null;
        self.save_tail = null;
        self.cur_list
            .aux_field
            .set_int((65536000i32).wrapping_neg());
        self.cur_list.ml_field = 0i32;
        self.cur_list.pg_field = 0i32;
        self.shown_mode = 0i32;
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
        // §272
        {
            let __for_end_2 = eqtb_size;
            k = int_base;
            while k <= __for_end_2 {
                self.xeq_level[crate::ix::U(((k) - 29277) as usize)] = level_one;
                k = k.wrapping_add(1);
            }
        }
        // §276
        self.no_new_control_sequence = true;
        self.prim[crate::ix::U((0i32) as usize)].set_lh(0i32);
        self.prim[crate::ix::U((0i32) as usize)].set_rh(0i32);
        {
            let __for_end_2 = prim_size;
            k = 1i32;
            while k <= __for_end_2 {
                {
                    let __v6 = (*self.prim.at::<2101>(crate::ix::U((0i32) as usize)));
                    self.prim[crate::ix::U((k) as usize)] = __v6;
                }
                k = k.wrapping_add(1);
            }
        }
        self.hash[crate::ix::U(((hash_base) - 514) as usize)].set_lh(0i32);
        self.hash[crate::ix::U(((hash_base) - 514) as usize)].set_rh(0i32);
        {
            let __for_end_2 = hash_top;
            k = 515i32;
            while k <= __for_end_2 {
                {
                    let __v7 = (*self
                        .hash
                        .at::<629679>(crate::ix::U(((hash_base) - 514) as usize)));
                    self.hash[crate::ix::U(((k) - 514) as usize)] = __v7;
                }
                k = k.wrapping_add(1);
            }
        }
        // §294
        self.save_ptr = 0i32;
        self.cur_level = level_one;
        self.cur_group = bottom_level;
        self.cur_boundary = 0i32;
        self.max_save_stack = 0i32;
        self.pk_save_stack = 0i32;
        // §309
        self.mag_set = 0i32;
        // §391
        self.is_in_csname = false;
        // §410
        self.cur_mark[crate::ix::U((top_mark_code) as usize)] = null;
        self.cur_mark[crate::ix::U((first_mark_code) as usize)] = null;
        self.cur_mark[crate::ix::U((bot_mark_code) as usize)] = null;
        self.cur_mark[crate::ix::U((split_first_mark_code) as usize)] = null;
        self.cur_mark[crate::ix::U((split_bot_mark_code) as usize)] = null;
        // §466
        self.cur_val = 0i32;
        self.cur_val_level = int_val;
        self.radix = 0i32;
        self.cur_order = normal;
        // §508
        {
            let __for_end_2 = 16i32;
            k = 0i32;
            while k <= __for_end_2 {
                self.read_open[crate::ix::U((k) as usize)] = closed;
                k = k.wrapping_add(1);
            }
        }
        // §517
        self.cond_ptr = null;
        self.if_limit = normal;
        self.cur_if = 0i32;
        self.if_line = 0i32;
        // §548
        crate::system::copy_str(&mut self.TEX_format_default, "TeXformats:plain.fmt");
        // §578
        {
            let __for_end_2 = font_max;
            k = font_base;
            while k <= __for_end_2 {
                {
                    let __v8 = false;
                    self.font_used[crate::ix::U((k) as usize)] = __v8;
                }
                k = k.wrapping_add(1);
            }
        }
        // §583
        self.null_character.set_b0(min_quarterword);
        self.null_character.set_b1(min_quarterword);
        self.null_character.set_b2(min_quarterword);
        self.null_character.set_b3(min_quarterword);
        // §621
        self.total_pages = 0i32;
        self.max_v = 0i32;
        self.max_h = 0i32;
        self.max_push = 0i32;
        self.last_bop = (1i32).wrapping_neg();
        self.doing_leaders = false;
        self.dead_cycles = 0i32;
        self.cur_s = (1i32).wrapping_neg();
        // §624
        self.half_buf = (dvi_buf_size / 2i32);
        self.dvi_limit = dvi_buf_size;
        self.dvi_ptr = 0i32;
        self.dvi_offset = 0i32;
        self.dvi_gone = 0i32;
        // §634
        self.down_ptr = null;
        self.right_ptr = null;
        // §678
        self.pdf_mem_ptr = 1i32;
        self.pdf_mem_size = inf_pdf_mem_size;
        // §682
        self.pdf_gone = ((0i32) as i64);
        self.pdf_os_mode = false;
        self.pdf_ptr = 0i32;
        self.pdf_op_ptr = 0i32;
        self.pdf_os_ptr = 0i32;
        self.pdf_os_cur_objnum = 0i32;
        self.pdf_os_cntr = 0i32;
        self.pdf_buf_size = pdf_op_buf_size;
        self.pdf_os_buf_size = inf_pdf_os_buf_size;
        self.pdf_buf_is_os = false;
        self.pdf_seek_write_length = false;
        self.zip_write_state = no_zip;
        self.pdf_version_written = false;
        self.fixed_pdfoutput_set = false;
        self.fixed_pdf_draftmode_set = false;
        // §689
        self.one_bp = 65782i32;
        self.one_hundred_bp = 6578176i32;
        self.one_hundred_inch = 473628672i32;
        self.one_inch = 226i32;
        self.ten_pow[crate::ix::U((0i32) as usize)] = 1i32;
        {
            let __for_end_2 = 9i32;
            i = 1i32;
            while i <= __for_end_2 {
                {
                    let __v9 = (10i32).wrapping_mul(
                        (*self
                            .ten_pow
                            .at::<10>(crate::ix::U(((i).wrapping_sub(1i32)) as usize))),
                    );
                    self.ten_pow[crate::ix::U((i) as usize)] = __v9;
                }
                i = i.wrapping_add(1);
            }
        }
        self.init_pdf_output = false;
        // §698
        self.obj_ptr = 0i32;
        self.sys_obj_ptr = 0i32;
        self.obj_tab_size = inf_obj_tab_size;
        self.dest_names_size = inf_dest_names_size;
        {
            let __for_end_2 = head_tab_max;
            k = 1i32;
            while k <= __for_end_2 {
                self.head_tab[crate::ix::U(((k) - 1) as usize)] = 0i32;
                k = k.wrapping_add(1);
            }
        }
        self.pdf_box_spec_media = 1i32;
        self.pdf_box_spec_crop = 2i32;
        self.pdf_box_spec_bleed = 3i32;
        self.pdf_box_spec_trim = 4i32;
        self.pdf_box_spec_art = 5i32;
        self.pdf_dummy_font = null_font;
        // §710
        self.pdf_resname_prefix = 0i32;
        self.last_tokens_string = 0i32;
        // §712
        self.vf_nf = 0i32;
        // §725
        self.vf_cur_s = 0i32;
        self.vf_stack_ptr = 0i32;
        // §821
        self.adjust_tail = null;
        self.last_badness = 0i32;
        // §831
        self.pre_adjust_tail = null;
        // §839
        self.pack_begin_line = 0i32;
        // §862
        self.empty_field.set_rh(empty);
        self.empty_field.set_lh(null);
        self.null_delimiter.set_b0(0i32);
        self.null_delimiter.set_b1(min_quarterword);
        self.null_delimiter.set_b2(0i32);
        self.null_delimiter.set_b3(min_quarterword);
        // §948
        self.align_ptr = null;
        self.cur_align = null;
        self.cur_span = null;
        self.cur_loop = null;
        self.cur_head = null;
        self.cur_tail = null;
        self.cur_pre_head = null;
        self.cur_pre_tail = null;
        // §1106
        {
            let __for_end_2 = hyph_size;
            z = 0i32;
            while z <= __for_end_2 {
                {
                    self.hyph_word[crate::ix::U((z) as usize)] = 0i32;
                    self.hyph_list[crate::ix::U((z) as usize)] = null;
                }
                z = z.wrapping_add(1);
            }
        }
        self.hyph_count = 0i32;
        // §1168
        self.output_active = false;
        self.output_can_end = false;
        self.insert_penalties = 0i32;
        // §1211
        self.ligature_present = false;
        self.cancel_boundary = false;
        self.lft_hit = false;
        self.rt_hit = false;
        self.ins_disc = false;
        // §1446
        self.after_token = 0i32;
        // §1461
        self.long_help_seen = false;
        // §1479
        self.format_ident = 0i32;
        // §1524
        {
            let __for_end_2 = 17i32;
            k = 0i32;
            while k <= __for_end_2 {
                {
                    let __v10 = false;
                    self.write_open[crate::ix::U((k) as usize)] = __v10;
                }
                k = k.wrapping_add(1);
            }
        }
        // §1552
        self.alt_rule = null;
        self.warn_pdfpagebox = true;
        // §1572
        self.count_do_snapy = 0i32;
        // §1585
        {
            let mut __f0 = ::core::mem::take(&mut self.epochseconds);
            let mut __f1 = ::core::mem::take(&mut self.microseconds);
            let __r = self.seconds_and_micros(&mut __f0, &mut __f1);
            self.epochseconds = __f0;
            self.microseconds = __f1;
            __r
        };
        self.init_start_time();
        // §1630
        self.pdf_first_outline = 0i32;
        self.pdf_last_outline = 0i32;
        self.pdf_parent_outline = 0i32;
        self.pdf_obj_count = 0i32;
        self.pdf_xform_count = 0i32;
        self.pdf_ximage_count = 0i32;
        self.pdf_dest_names_ptr = 0i32;
        self.pdf_info_toks = null;
        self.pdf_catalog_toks = null;
        self.pdf_names_toks = null;
        self.pdf_catalog_openaction = 0i32;
        self.pdf_trailer_toks = null;
        self.pdf_trailer_id_toks = null;
        self.gen_faked_interword_space = false;
        self.gen_running_link = true;
        self.pdf_space_font_name = 1948i32;
        // §1635
        self.pdf_link_stack_ptr = 0i32;
        // §1707
        self.LR_ptr = null;
        self.LR_problems = 0i32;
        self.cur_dir = left_to_right;
        // §1752
        self.pseudo_files = null;
        // §1818
        self.sa_root[crate::ix::U((mark_val) as usize)] = null;
        self.sa_null.set_hh_lh(null);
        self.sa_null.set_hh_rh(null);
        // §1837
        self.sa_chain = null;
        self.sa_level = level_zero;
        // §1861
        self.disc_ptr[crate::ix::U(((last_box_code) - 1) as usize)] = null;
        self.disc_ptr[crate::ix::U(((vsplit_code) - 1) as usize)] = null;
        // §1871
        self.enctex_enabled_p = false;
        // §1883
        self.expand_depth_count = 0i32;
        self.pk_dpi = 72i32;
        // §1885
        self.edit_name_start = 0i32;
        // §1891
        self.stop_at_space = true;
        // §1898
        self.mltex_enabled_p = false;
        // §1917
        self.synctex_tag_counter = 0i32;
        self.synctex_node_counter = 0i32;
        self.synctex_state = synctex_unknown;
        self.synctex_reset();
        // §1938
        self.halting_on_error_p = false;
        self.kpse_make_tex_discard_errors = false;
        // §1952
        self.intr_state[crate::ix::U((100i32) as usize)] = hash_base;
        self.intr_state[crate::ix::U((101i32) as usize)] = frozen_control_sequence;
        self.intr_state[crate::ix::U((102i32) as usize)] = font_id_base;
        self.intr_state[crate::ix::U((103i32) as usize)] = undefined_control_sequence;
        self.intr_state[crate::ix::U((104i32) as usize)] = glue_base;
        self.intr_state[crate::ix::U((105i32) as usize)] = local_base;
        self.intr_state[crate::ix::U((106i32) as usize)] = toks_base;
        self.intr_state[crate::ix::U((107i32) as usize)] = box_base;
        self.intr_state[crate::ix::U((108i32) as usize)] = cur_font_loc;
        self.intr_state[crate::ix::U((109i32) as usize)] = cat_code_base;
        self.intr_state[crate::ix::U((110i32) as usize)] = int_base;
        self.intr_state[crate::ix::U((111i32) as usize)] = eqtb_size;
        self.intr_state[crate::ix::U((112i32) as usize)] = single_base;
        self.intr_state[crate::ix::U((113i32) as usize)] = null_cs;
        self.intr_state[crate::ix::U((114i32) as usize)] = math_font_base;
        self.intr_state[crate::ix::U((115i32) as usize)] = lc_code_base;
        self.intr_state[crate::ix::U((116i32) as usize)] = count_base;
        self.intr_state[crate::ix::U((117i32) as usize)] = dimen_base;
        self.intr_state[crate::ix::U((118i32) as usize)] = del_code_base;
        self.intr_state[crate::ix::U((119i32) as usize)] = math_code_base;
        self.intr_state[crate::ix::U((120i32) as usize)] = hash_prime;
        self.intr_state[crate::ix::U((121i32) as usize)] = eqtb_top;
        self.intr_on = self.flashtex_intr_enabled();
        // §1957
        self.ls_cond_depth = 0i32;
        // §1961
        self.bm_rec_on = false;
        self.bm_at_switch = false;
        self.bm_font_version = 0i32;
        self.bm_hyph_version = 0i32;
        self.bm_in_ign = false;
        self.bm_ign_stop = false;
        self.bm_span_cs = 0i32;
        self.bm_on = self.flashtex_bm_enabled();
        // §1968
        self.seg_ptr = 0i32;
        // §8
        if self.ini_version() {
            {
                // §182
                {
                    let __for_end_4 = lo_mem_stat_max;
                    k = 1i32;
                    while k <= __for_end_4 {
                        __av_mem[crate::ix::U((k) as usize)].set_int(0i32);
                        k = k.wrapping_add(1);
                    }
                }
                k = mem_bot;
                while (k <= lo_mem_stat_max) {
                    {
                        __av_mem[crate::ix::U((k) as usize)].set_hh_rh(1i32);
                        __av_mem[crate::ix::U((k) as usize)].set_hh_b0(normal);
                        __av_mem[crate::ix::U((k) as usize)].set_hh_b1(normal);
                        k = (k).wrapping_add(4i32);
                    }
                }
                __av_mem[crate::ix::U((6i32) as usize)].set_int(unity);
                __av_mem[crate::ix::U((fil_glue) as usize)].set_hh_b0(fil);
                __av_mem[crate::ix::U((10i32) as usize)].set_int(unity);
                __av_mem[crate::ix::U((fill_glue) as usize)].set_hh_b0(fill);
                __av_mem[crate::ix::U((14i32) as usize)].set_int(unity);
                __av_mem[crate::ix::U((ss_glue) as usize)].set_hh_b0(fil);
                __av_mem[crate::ix::U((15i32) as usize)].set_int(unity);
                __av_mem[crate::ix::U((ss_glue) as usize)].set_hh_b1(fil);
                __av_mem[crate::ix::U((18i32) as usize)].set_int((65536i32).wrapping_neg());
                __av_mem[crate::ix::U((fil_neg_glue) as usize)].set_hh_b0(fil);
                self.rover = 20i32;
                {
                    let __ix11 = self.rover;
                    __av_mem[crate::ix::U((__ix11) as usize)].set_hh_rh(empty_flag);
                }
                {
                    let __ix12 = self.rover;
                    __av_mem[crate::ix::U((__ix12) as usize)].set_hh_lh(1000i32);
                }
                {
                    let __ix13 = (self.rover).wrapping_add(1i32);
                    let __v14 = self.rover;
                    __av_mem[crate::ix::U((__ix13) as usize)].set_hh_lh(__v14);
                }
                {
                    let __ix15 = (self.rover).wrapping_add(1i32);
                    let __v16 = self.rover;
                    __av_mem[crate::ix::U((__ix15) as usize)].set_hh_rh(__v16);
                }
                self.lo_mem_max = (self.rover).wrapping_add(1000i32);
                {
                    let __ix17 = self.lo_mem_max;
                    __av_mem[crate::ix::U((__ix17) as usize)].set_hh_rh(null);
                }
                {
                    let __ix18 = self.lo_mem_max;
                    __av_mem[crate::ix::U((__ix18) as usize)].set_hh_lh(null);
                }
                {
                    let __for_end_4 = mem_top;
                    k = hi_mem_stat_min;
                    while k <= __for_end_4 {
                        {
                            let __v19 = __av_mem[crate::ix::U((self.lo_mem_max) as usize)];
                            __av_mem[crate::ix::U((k) as usize)] = __v19;
                        }
                        k = k.wrapping_add(1);
                    }
                }
                // §967
                __av_mem[crate::ix::U((omit_template) as usize)].set_hh_lh(end_template_token);
                // §974
                __av_mem[crate::ix::U((end_span) as usize)].set_hh_rh(256i32);
                __av_mem[crate::ix::U((end_span) as usize)].set_hh_lh(null);
                // §997
                __av_mem[crate::ix::U((last_active) as usize)].set_hh_b0(hyphenated);
                __av_mem[crate::ix::U((4999993i32) as usize)].set_hh_lh(max_halfword);
                __av_mem[crate::ix::U((last_active) as usize)].set_hh_b1(0i32);
                // §1159
                __av_mem[crate::ix::U((page_ins_head) as usize)].set_hh_b1(255i32);
                __av_mem[crate::ix::U((page_ins_head) as usize)].set_hh_b0(split_up);
                __av_mem[crate::ix::U((page_ins_head) as usize)].set_hh_rh(page_ins_head);
                // §1166
                __av_mem[crate::ix::U((page_head) as usize)].set_hh_b0(glue_node);
                __av_mem[crate::ix::U((page_head) as usize)].set_hh_b1(normal);
                // §182
                self.avail = null;
                self.mem_end = mem_top;
                self.hi_mem_min = hi_mem_stat_min;
                self.var_used = 20i32;
                self.dyn_used = hi_mem_stat_usage;
                // §240
                __av_eqtb[crate::ix::U(((undefined_control_sequence) - 1) as usize)]
                    .set_hh_b0(undefined_cs);
                __av_eqtb[crate::ix::U(((undefined_control_sequence) - 1) as usize)]
                    .set_hh_rh(null);
                __av_eqtb[crate::ix::U(((undefined_control_sequence) - 1) as usize)]
                    .set_hh_b1(level_zero);
                {
                    let __for_end_4 = eqtb_top;
                    k = active_base;
                    while k <= __for_end_4 {
                        {
                            let __v20 = __av_eqtb
                                [crate::ix::U(((undefined_control_sequence) - 1) as usize)];
                            __av_eqtb[crate::ix::U(((k) - 1) as usize)] = __v20;
                        }
                        k = k.wrapping_add(1);
                    }
                }
                // §246
                __av_eqtb[crate::ix::U(((glue_base) - 1) as usize)].set_hh_rh(zero_glue);
                __av_eqtb[crate::ix::U(((glue_base) - 1) as usize)].set_hh_b1(level_one);
                __av_eqtb[crate::ix::U(((glue_base) - 1) as usize)].set_hh_b0(glue_ref);
                {
                    let __for_end_4 = 27157i32;
                    k = 26629i32;
                    while k <= __for_end_4 {
                        {
                            let __v21 = __av_eqtb[crate::ix::U(((glue_base) - 1) as usize)];
                            __av_eqtb[crate::ix::U(((k) - 1) as usize)] = __v21;
                        }
                        k = k.wrapping_add(1);
                    }
                }
                {
                    let __v22 =
                        (__av_mem[crate::ix::U((zero_glue) as usize)].hh_rh()).wrapping_add(530i32);
                    __av_mem[crate::ix::U((zero_glue) as usize)].set_hh_rh(__v22);
                }
                // §250
                __av_eqtb[crate::ix::U(((par_shape_loc) - 1) as usize)].set_hh_rh(null);
                __av_eqtb[crate::ix::U(((par_shape_loc) - 1) as usize)].set_hh_b0(shape_ref);
                __av_eqtb[crate::ix::U(((par_shape_loc) - 1) as usize)].set_hh_b1(level_one);
                {
                    let __for_end_4 = 27432i32;
                    k = etex_pen_base;
                    while k <= __for_end_4 {
                        {
                            let __v23 = __av_eqtb[crate::ix::U(((par_shape_loc) - 1) as usize)];
                            __av_eqtb[crate::ix::U(((k) - 1) as usize)] = __v23;
                        }
                        k = k.wrapping_add(1);
                    }
                }
                {
                    let __for_end_4 = 27428i32;
                    k = output_routine_loc;
                    while k <= __for_end_4 {
                        {
                            let __v24 = __av_eqtb
                                [crate::ix::U(((undefined_control_sequence) - 1) as usize)];
                            __av_eqtb[crate::ix::U(((k) - 1) as usize)] = __v24;
                        }
                        k = k.wrapping_add(1);
                    }
                }
                __av_eqtb[crate::ix::U(((27433i32) - 1) as usize)].set_hh_rh(null);
                __av_eqtb[crate::ix::U(((box_base) - 1) as usize)].set_hh_b0(box_ref);
                __av_eqtb[crate::ix::U(((box_base) - 1) as usize)].set_hh_b1(level_one);
                {
                    let __for_end_4 = 27688i32;
                    k = 27434i32;
                    while k <= __for_end_4 {
                        {
                            let __v25 = __av_eqtb[crate::ix::U(((box_base) - 1) as usize)];
                            __av_eqtb[crate::ix::U(((k) - 1) as usize)] = __v25;
                        }
                        k = k.wrapping_add(1);
                    }
                }
                __av_eqtb[crate::ix::U(((cur_font_loc) - 1) as usize)].set_hh_rh(null_font);
                __av_eqtb[crate::ix::U(((cur_font_loc) - 1) as usize)].set_hh_b0(data);
                __av_eqtb[crate::ix::U(((cur_font_loc) - 1) as usize)].set_hh_b1(level_one);
                {
                    let __for_end_4 = 27740i32;
                    k = math_font_base;
                    while k <= __for_end_4 {
                        {
                            let __v26 = __av_eqtb[crate::ix::U(((cur_font_loc) - 1) as usize)];
                            __av_eqtb[crate::ix::U(((k) - 1) as usize)] = __v26;
                        }
                        k = k.wrapping_add(1);
                    }
                }
                __av_eqtb[crate::ix::U(((cat_code_base) - 1) as usize)].set_hh_rh(0i32);
                __av_eqtb[crate::ix::U(((cat_code_base) - 1) as usize)].set_hh_b0(data);
                __av_eqtb[crate::ix::U(((cat_code_base) - 1) as usize)].set_hh_b1(level_one);
                {
                    let __for_end_4 = 29276i32;
                    k = 27742i32;
                    while k <= __for_end_4 {
                        {
                            let __v27 = __av_eqtb[crate::ix::U(((cat_code_base) - 1) as usize)];
                            __av_eqtb[crate::ix::U(((k) - 1) as usize)] = __v27;
                        }
                        k = k.wrapping_add(1);
                    }
                }
                {
                    let __for_end_4 = 255i32;
                    k = 0i32;
                    while k <= __for_end_4 {
                        {
                            __av_eqtb
                                [crate::ix::U((((cat_code_base).wrapping_add(k)) - 1) as usize)]
                            .set_hh_rh(other_char);
                            __av_eqtb
                                [crate::ix::U((((math_code_base).wrapping_add(k)) - 1) as usize)]
                            .set_hh_rh(k);
                            __av_eqtb
                                [crate::ix::U((((sf_code_base).wrapping_add(k)) - 1) as usize)]
                            .set_hh_rh(1000i32);
                        }
                        k = k.wrapping_add(1);
                    }
                }
                __av_eqtb[crate::ix::U(((27754i32) - 1) as usize)].set_hh_rh(car_ret);
                __av_eqtb[crate::ix::U(((27773i32) - 1) as usize)].set_hh_rh(spacer);
                __av_eqtb[crate::ix::U(((27833i32) - 1) as usize)].set_hh_rh(escape);
                __av_eqtb[crate::ix::U(((27778i32) - 1) as usize)].set_hh_rh(comment);
                __av_eqtb[crate::ix::U(((27868i32) - 1) as usize)].set_hh_rh(invalid_char);
                __av_eqtb[crate::ix::U(((27741i32) - 1) as usize)].set_hh_rh(ignore);
                {
                    let __for_end_4 = 57i32;
                    k = 48i32;
                    while k <= __for_end_4 {
                        __av_eqtb[crate::ix::U((((math_code_base).wrapping_add(k)) - 1) as usize)]
                            .set_hh_rh((k).wrapping_add(28672i32));
                        k = k.wrapping_add(1);
                    }
                }
                {
                    let __for_end_4 = 90i32;
                    k = 65i32;
                    while k <= __for_end_4 {
                        {
                            __av_eqtb
                                [crate::ix::U((((cat_code_base).wrapping_add(k)) - 1) as usize)]
                            .set_hh_rh(letter);
                            __av_eqtb[crate::ix::U(
                                ((((cat_code_base).wrapping_add(k)).wrapping_add(32i32)) - 1)
                                    as usize,
                            )]
                            .set_hh_rh(letter);
                            __av_eqtb
                                [crate::ix::U((((math_code_base).wrapping_add(k)) - 1) as usize)]
                            .set_hh_rh((k).wrapping_add(28928i32));
                            __av_eqtb[crate::ix::U(
                                ((((math_code_base).wrapping_add(k)).wrapping_add(32i32)) - 1)
                                    as usize,
                            )]
                            .set_hh_rh((k).wrapping_add(28960i32));
                            __av_eqtb
                                [crate::ix::U((((lc_code_base).wrapping_add(k)) - 1) as usize)]
                            .set_hh_rh((k).wrapping_add(32i32));
                            __av_eqtb[crate::ix::U(
                                ((((lc_code_base).wrapping_add(k)).wrapping_add(32i32)) - 1)
                                    as usize,
                            )]
                            .set_hh_rh((k).wrapping_add(32i32));
                            __av_eqtb
                                [crate::ix::U((((uc_code_base).wrapping_add(k)) - 1) as usize)]
                            .set_hh_rh(k);
                            __av_eqtb[crate::ix::U(
                                ((((uc_code_base).wrapping_add(k)).wrapping_add(32i32)) - 1)
                                    as usize,
                            )]
                            .set_hh_rh(k);
                            __av_eqtb
                                [crate::ix::U((((sf_code_base).wrapping_add(k)) - 1) as usize)]
                            .set_hh_rh(999i32);
                        }
                        k = k.wrapping_add(1);
                    }
                }
                // §258
                {
                    let __for_end_4 = 29646i32;
                    k = int_base;
                    while k <= __for_end_4 {
                        __av_eqtb[crate::ix::U(((k) - 1) as usize)].set_int(0i32);
                        k = k.wrapping_add(1);
                    }
                }
                __av_eqtb[crate::ix::U(((29332i32) - 1) as usize)].set_int(256i32);
                __av_eqtb[crate::ix::U(((29333i32) - 1) as usize)].set_int((1i32).wrapping_neg());
                __av_eqtb[crate::ix::U(((29294i32) - 1) as usize)].set_int(1000i32);
                __av_eqtb[crate::ix::U(((29278i32) - 1) as usize)].set_int(10000i32);
                __av_eqtb[crate::ix::U(((29318i32) - 1) as usize)].set_int(1i32);
                __av_eqtb[crate::ix::U(((29317i32) - 1) as usize)].set_int(25i32);
                __av_eqtb[crate::ix::U(((29322i32) - 1) as usize)].set_int(92i32);
                __av_eqtb[crate::ix::U(((29325i32) - 1) as usize)].set_int(carriage_return);
                {
                    let __for_end_4 = 255i32;
                    k = 0i32;
                    while k <= __for_end_4 {
                        __av_eqtb[crate::ix::U((((del_code_base).wrapping_add(k)) - 1) as usize)]
                            .set_int((1i32).wrapping_neg());
                        k = k.wrapping_add(1);
                    }
                }
                __av_eqtb[crate::ix::U(((29693i32) - 1) as usize)].set_int(0i32);
                __av_eqtb[crate::ix::U(((29337i32) - 1) as usize)].set_int((1i32).wrapping_neg());
                // §268
                {
                    let __for_end_4 = eqtb_size;
                    k = dimen_base;
                    while k <= __for_end_4 {
                        __av_eqtb[crate::ix::U(((k) - 1) as usize)].set_int(0i32);
                        k = k.wrapping_add(1);
                    }
                }
                // §277
                self.prim_used = prim_size;
                self.hash_used = frozen_control_sequence;
                self.hash_high = 0i32;
                self.cs_count = 0i32;
                __av_eqtb[crate::ix::U(((frozen_dont_expand) - 1) as usize)].set_hh_b0(dont_expand);
                self.hash[crate::ix::U(((frozen_dont_expand) - 514) as usize)].set_rh(585i32);
                __av_eqtb[crate::ix::U(((frozen_primitive) - 1) as usize)].set_hh_b0(ignore_spaces);
                __av_eqtb[crate::ix::U(((frozen_primitive) - 1) as usize)].set_hh_rh(1i32);
                __av_eqtb[crate::ix::U(((frozen_primitive) - 1) as usize)].set_hh_b1(level_one);
                self.hash[crate::ix::U(((frozen_primitive) - 514) as usize)].set_rh(586i32);
                // §579
                self.font_ptr = null_font;
                self.fmem_ptr = 7i32;
                self.font_name[crate::ix::U((null_font) as usize)] = 969i32;
                self.font_area[crate::ix::U((null_font) as usize)] = 345i32;
                self.hyphen_char[crate::ix::U((null_font) as usize)] = 45i32;
                self.skew_char[crate::ix::U((null_font) as usize)] = (1i32).wrapping_neg();
                self.bchar_label[crate::ix::U((null_font) as usize)] = non_address;
                self.font_bchar[crate::ix::U((null_font) as usize)] = non_char;
                self.font_false_bchar[crate::ix::U((null_font) as usize)] = non_char;
                self.font_bc[crate::ix::U((null_font) as usize)] = 1i32;
                self.font_ec[crate::ix::U((null_font) as usize)] = 0i32;
                self.font_size[crate::ix::U((null_font) as usize)] = 0i32;
                self.font_dsize[crate::ix::U((null_font) as usize)] = 0i32;
                self.char_base[crate::ix::U((null_font) as usize)] = 0i32;
                self.width_base[crate::ix::U((null_font) as usize)] = 0i32;
                self.height_base[crate::ix::U((null_font) as usize)] = 0i32;
                self.depth_base[crate::ix::U((null_font) as usize)] = 0i32;
                self.italic_base[crate::ix::U((null_font) as usize)] = 0i32;
                self.lig_kern_base[crate::ix::U((null_font) as usize)] = 0i32;
                self.kern_base[crate::ix::U((null_font) as usize)] = 0i32;
                self.exten_base[crate::ix::U((null_font) as usize)] = 0i32;
                self.font_glue[crate::ix::U((null_font) as usize)] = null;
                self.font_params[crate::ix::U((null_font) as usize)] = 7i32;
                self.param_base[crate::ix::U((null_font) as usize)] = (1i32).wrapping_neg();
                {
                    let __for_end_4 = 6i32;
                    k = 0i32;
                    while k <= __for_end_4 {
                        self.font_info[crate::ix::U((k) as usize)].set_int(0i32);
                        k = k.wrapping_add(1);
                    }
                }
                // §673
                {
                    let __v28 = ((self.one_hundred_inch).wrapping_add(50i32) / 100i32);
                    __av_eqtb[crate::ix::U(((29924i32) - 1) as usize)].set_int(__v28);
                }
                {
                    let __v29 = ((self.one_hundred_inch).wrapping_add(50i32) / 100i32);
                    __av_eqtb[crate::ix::U(((29925i32) - 1) as usize)].set_int(__v29);
                }
                __av_eqtb[crate::ix::U(((29343i32) - 1) as usize)].set_int(9i32);
                __av_eqtb[crate::ix::U(((29363i32) - 1) as usize)].set_int(0i32);
                __av_eqtb[crate::ix::U(((29344i32) - 1) as usize)].set_int(3i32);
                __av_eqtb[crate::ix::U(((29346i32) - 1) as usize)].set_int(72i32);
                __av_eqtb[crate::ix::U(((29351i32) - 1) as usize)].set_int(1i32);
                __av_eqtb[crate::ix::U(((29352i32) - 1) as usize)].set_int(4i32);
                __av_eqtb[crate::ix::U(((29356i32) - 1) as usize)].set_int(1000i32);
                __av_eqtb[crate::ix::U(((29357i32) - 1) as usize)].set_int(2200i32);
                __av_eqtb[crate::ix::U(((29358i32) - 1) as usize)].set_int(1i32);
                __av_eqtb[crate::ix::U(((29359i32) - 1) as usize)].set_int(0i32);
                {
                    let __v30 = self.one_bp;
                    __av_eqtb[crate::ix::U(((29936i32) - 1) as usize)].set_int(__v30);
                }
                __av_eqtb[crate::ix::U(((29368i32) - 1) as usize)].set_int(0i32);
                // §1065
                __av_eqtb[crate::ix::U(((29935i32) - 1) as usize)]
                    .set_int((65536000i32).wrapping_neg());
                {
                    let __v31 = __av_eqtb[crate::ix::U(((29935i32) - 1) as usize)].int();
                    __av_eqtb[crate::ix::U(((29933i32) - 1) as usize)].set_int(__v31);
                }
                {
                    let __v32 = __av_eqtb[crate::ix::U(((29935i32) - 1) as usize)].int();
                    __av_eqtb[crate::ix::U(((29934i32) - 1) as usize)].set_int(__v32);
                }
                {
                    let __v33 = __av_eqtb[crate::ix::U(((29935i32) - 1) as usize)].int();
                    __av_eqtb[crate::ix::U(((29931i32) - 1) as usize)].set_int(__v33);
                }
                {
                    let __v34 = __av_eqtb[crate::ix::U(((29935i32) - 1) as usize)].int();
                    __av_eqtb[crate::ix::U(((29932i32) - 1) as usize)].set_int(__v34);
                }
                // §1124
                {
                    let __for_end_4 = trie_op_size;
                    k = (trie_op_size).wrapping_neg();
                    while k <= __for_end_4 {
                        self.trie_op_hash[crate::ix::U(((k) + 35111) as usize)] = 0i32;
                        k = k.wrapping_add(1);
                    }
                }
                {
                    let __for_end_4 = 255i32;
                    k = 0i32;
                    while k <= __for_end_4 {
                        self.trie_used[crate::ix::U((k) as usize)] = min_quarterword;
                        k = k.wrapping_add(1);
                    }
                }
                self.trie_op_ptr = 0i32;
                // §1129
                self.trie_not_ready = true;
                self.trie_l[crate::ix::U((0i32) as usize)] = 0i32;
                self.trie_c[crate::ix::U((0i32) as usize)] = 0i32;
                self.trie_ptr = 0i32;
                // §1395
                self.hash[crate::ix::U(((frozen_protection) - 514) as usize)].set_rh(1623i32);
                // §1480
                if self.ini_version() {
                    self.format_ident = 1710i32;
                }
                // §1617
                self.hash[crate::ix::U(((end_write) - 514) as usize)].set_rh(1933i32);
                __av_eqtb[crate::ix::U(((end_write) - 1) as usize)].set_hh_b1(level_one);
                __av_eqtb[crate::ix::U(((end_write) - 1) as usize)].set_hh_b0(outer_call);
                __av_eqtb[crate::ix::U(((end_write) - 1) as usize)].set_hh_rh(null);
                // §1654
                self.eTeX_mode = 0i32;
                // §1813
                self.max_reg_num = 255i32;
                self.max_reg_help_line = 800i32;
                // §1819
                {
                    let __for_end_4 = tok_val;
                    i = int_val;
                    while i <= __for_end_4 {
                        self.sa_root[crate::ix::U((i) as usize)] = null;
                        i = i.wrapping_add(1);
                    }
                }
                // §1855
                self.trie_r[crate::ix::U((0i32) as usize)] = 0i32;
                self.hyph_start = 0i32;
            }
        }
    }

    /// The macros of \.{pdftex.h}, as \PASCAL\ routines. They come after the
    /// external declarations and before the basic printing procedures.
    /// @<Declare the routines of pdf\TeX's C parts
    // §1889
    pub fn pdf_char_bit(&mut self, mut c: eight_bits) -> i32 {
        let mut pdf_char_bit: i32 = 0;
        let mut k: i32 = 0; // §1889
        let mut b: i32 = 0; // §1889
        b = 1i32;
        {
            let __for_end_2 = (c % 8i32);
            k = 1i32;
            while k <= __for_end_2 {
                b = (b).wrapping_add(b);
                k = k.wrapping_add(1);
            }
        }
        pdf_char_bit = b;
        pdf_char_bit
    }

    /// The macros of \.{pdftex.h}, as \PASCAL\ routines. They come after the
    /// external declarations and before the basic printing procedures.
    /// @<Declare the routines of pdf\TeX's C parts
    // §1889
    pub fn pdf_char_marked(&mut self, mut f: internal_font_number, mut c: eight_bits) -> bool {
        let mut pdf_char_marked: bool = false;
        pdf_char_marked = ((((self.pdf_char_used[crate::ix::U((f) as usize)]
            [crate::ix::U((c / 8i32) as usize)])
        .total_div(self.pdf_char_bit(c)))
            % 2)
            != 0);
        pdf_char_marked
    }

    /// The macros of \.{pdftex.h}, as \PASCAL\ routines. They come after the
    /// external declarations and before the basic printing procedures.
    /// @<Declare the routines of pdf\TeX's C parts
    // §1889
    pub fn pdf_mark_char(&mut self, mut f: internal_font_number, mut c: eight_bits) {
        if (!self.pdf_char_marked(f, c)) {
            {
                let __v35 = (self.pdf_char_used[crate::ix::U((f) as usize)]
                    [crate::ix::U((c / 8i32) as usize)])
                .wrapping_add(self.pdf_char_bit(c));
                self.pdf_char_used[crate::ix::U((f) as usize)][crate::ix::U((c / 8i32) as usize)] =
                    __v35;
            }
        }
    }

    /// The macros of \.{pdftex.h}, as \PASCAL\ routines. They come after the
    /// external declarations and before the basic printing procedures.
    /// @<Declare the routines of pdf\TeX's C parts
    // §1889
    pub fn get_lp_code(&mut self, mut f: internal_font_number, mut c: eight_bits) -> i32 {
        let mut get_lp_code: i32 = 0;
        if (self.pdf_font_lp_base[crate::ix::U((f) as usize)] == 0i32) {
            get_lp_code = 0i32;
        } else {
            get_lp_code = self.pdf_mem[crate::ix::U(
                ((self.pdf_font_lp_base[crate::ix::U((f) as usize)]).wrapping_add(c)) as usize,
            )];
        }
        get_lp_code
    }

    /// The macros of \.{pdftex.h}, as \PASCAL\ routines. They come after the
    /// external declarations and before the basic printing procedures.
    /// @<Declare the routines of pdf\TeX's C parts
    // §1889
    pub fn get_rp_code(&mut self, mut f: internal_font_number, mut c: eight_bits) -> i32 {
        let mut get_rp_code: i32 = 0;
        if (self.pdf_font_rp_base[crate::ix::U((f) as usize)] == 0i32) {
            get_rp_code = 0i32;
        } else {
            get_rp_code = self.pdf_mem[crate::ix::U(
                ((self.pdf_font_rp_base[crate::ix::U((f) as usize)]).wrapping_add(c)) as usize,
            )];
        }
        get_rp_code
    }

    /// The macros of \.{pdftex.h}, as \PASCAL\ routines. They come after the
    /// external declarations and before the basic printing procedures.
    /// @<Declare the routines of pdf\TeX's C parts
    // §1889
    pub fn get_ef_code(&mut self, mut f: internal_font_number, mut c: eight_bits) -> i32 {
        let mut get_ef_code: i32 = 0;
        if (self.pdf_font_ef_base[crate::ix::U((f) as usize)] == 0i32) {
            get_ef_code = 1000i32;
        } else {
            get_ef_code = self.pdf_mem[crate::ix::U(
                ((self.pdf_font_ef_base[crate::ix::U((f) as usize)]).wrapping_add(c)) as usize,
            )];
        }
        get_ef_code
    }

    /// The macros of \.{pdftex.h}, as \PASCAL\ routines. They come after the
    /// external declarations and before the basic printing procedures.
    /// @<Declare the routines of pdf\TeX's C parts
    // §1889
    pub fn get_kn_bs_code(&mut self, mut f: internal_font_number, mut c: i32) -> i32 {
        let mut get_kn_bs_code: i32 = 0;
        let mut i: i32 = 0; // §1889
        i = self.pdf_font_kn_bs_base[crate::ix::U((f) as usize)];
        if (i == 0i32) {
            get_kn_bs_code = 0i32;
        } else {
            {
                i = (i).wrapping_add(c);
                if ((i < 0i32) || (i > self.pdf_mem_size)) {
                    get_kn_bs_code = 0i32;
                } else {
                    get_kn_bs_code = self.pdf_mem[crate::ix::U((i) as usize)];
                }
            }
        }
        get_kn_bs_code
    }

    /// The macros of \.{pdftex.h}, as \PASCAL\ routines. They come after the
    /// external declarations and before the basic printing procedures.
    /// @<Declare the routines of pdf\TeX's C parts
    // §1889
    pub fn get_st_bs_code(&mut self, mut f: internal_font_number, mut c: i32) -> i32 {
        let mut get_st_bs_code: i32 = 0;
        let mut i: i32 = 0; // §1889
        i = self.pdf_font_st_bs_base[crate::ix::U((f) as usize)];
        if (i == 0i32) {
            get_st_bs_code = 0i32;
        } else {
            {
                i = (i).wrapping_add(c);
                if ((i < 0i32) || (i > self.pdf_mem_size)) {
                    get_st_bs_code = 0i32;
                } else {
                    get_st_bs_code = self.pdf_mem[crate::ix::U((i) as usize)];
                }
            }
        }
        get_st_bs_code
    }

    /// The macros of \.{pdftex.h}, as \PASCAL\ routines. They come after the
    /// external declarations and before the basic printing procedures.
    /// @<Declare the routines of pdf\TeX's C parts
    // §1889
    pub fn get_sh_bs_code(&mut self, mut f: internal_font_number, mut c: i32) -> i32 {
        let mut get_sh_bs_code: i32 = 0;
        let mut i: i32 = 0; // §1889
        i = self.pdf_font_sh_bs_base[crate::ix::U((f) as usize)];
        if (i == 0i32) {
            get_sh_bs_code = 0i32;
        } else {
            {
                i = (i).wrapping_add(c);
                if ((i < 0i32) || (i > self.pdf_mem_size)) {
                    get_sh_bs_code = 0i32;
                } else {
                    get_sh_bs_code = self.pdf_mem[crate::ix::U((i) as usize)];
                }
            }
        }
        get_sh_bs_code
    }

    /// The macros of \.{pdftex.h}, as \PASCAL\ routines. They come after the
    /// external declarations and before the basic printing procedures.
    /// @<Declare the routines of pdf\TeX's C parts
    // §1889
    pub fn get_kn_bc_code(&mut self, mut f: internal_font_number, mut c: eight_bits) -> i32 {
        let mut get_kn_bc_code: i32 = 0;
        if (self.pdf_font_kn_bc_base[crate::ix::U((f) as usize)] == 0i32) {
            get_kn_bc_code = 0i32;
        } else {
            get_kn_bc_code = self.pdf_mem[crate::ix::U(
                ((self.pdf_font_kn_bc_base[crate::ix::U((f) as usize)]).wrapping_add(c)) as usize,
            )];
        }
        get_kn_bc_code
    }

    /// The macros of \.{pdftex.h}, as \PASCAL\ routines. They come after the
    /// external declarations and before the basic printing procedures.
    /// @<Declare the routines of pdf\TeX's C parts
    // §1889
    pub fn get_kn_ac_code(&mut self, mut f: internal_font_number, mut c: eight_bits) -> i32 {
        let mut get_kn_ac_code: i32 = 0;
        if (self.pdf_font_kn_ac_base[crate::ix::U((f) as usize)] == 0i32) {
            get_kn_ac_code = 0i32;
        } else {
            get_kn_ac_code = self.pdf_mem[crate::ix::U(
                ((self.pdf_font_kn_ac_base[crate::ix::U((f) as usize)]).wrapping_add(c)) as usize,
            )];
        }
        get_kn_ac_code
    }

    /// The macros of \.{pdftex.h}, as \PASCAL\ routines. They come after the
    /// external declarations and before the basic printing procedures.
    /// @<Declare the routines of pdf\TeX's C parts
    // §1889
    pub fn pdf_buf_get(&mut self, mut i: i32) -> eight_bits {
        let mut pdf_buf_get: eight_bits = 0;
        if self.pdf_buf_is_os {
            pdf_buf_get = self.pdf_os_buf[crate::ix::U((i) as usize)];
        } else {
            pdf_buf_get = self.pdf_op_buf[crate::ix::U((i) as usize)];
        }
        pdf_buf_get
    }

    /// The macros of \.{pdftex.h}, as \PASCAL\ routines. They come after the
    /// external declarations and before the basic printing procedures.
    /// @<Declare the routines of pdf\TeX's C parts
    // §1889
    pub fn pdf_buf_set(&mut self, mut i: i32, mut b: eight_bits) {
        if self.pdf_buf_is_os {
            self.pdf_os_buf[crate::ix::U((i) as usize)] = b;
        } else {
            self.pdf_op_buf[crate::ix::U((i) as usize)] = b;
        }
    }

    /// tex.ch's `scan_file_name_braced` (its part \.{[54/web2c]}): when
    /// `scan_file_name` finds a `left_brace`, the file name is a balanced token
    /// list, expanded as it is read, converted into a string and fed to `more_name`
    /// character by character, with spaces allowed.
    /// @<Declare web2c's file-name procedures
    // §1892
    pub fn scan_file_name_braced(&mut self) {
        let mut save_scanner_status: small_number = 0; // §1892
        let mut save_def_ref: halfword = 0; // §1892
        let mut save_cur_cs: halfword = 0; // §1892
        let mut s: str_number = 0; // §1892
        let mut p: halfword = 0; // §1892
        let mut i: i32 = 0; // §1892
        let mut save_stop_at_space: bool = false; // §1892
        let mut dummy: bool = false; // §1892
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        save_scanner_status = self.scanner_status;
        save_def_ref = self.def_ref;
        save_cur_cs = self.cur_cs;
        self.cur_cs = self.warning_index;
        if (self.scan_toks(false, true) != 0i32) {}
        self.old_setting = self.selector;
        self.selector = new_string;
        self.show_token_list(
            __av_mem[crate::ix::U((self.def_ref) as usize)].hh_rh(),
            null,
            (pool_size).wrapping_sub(self.pool_ptr),
        );
        self.selector = self.old_setting;
        s = self.make_string();
        self.delete_token_ref(self.def_ref);
        self.def_ref = save_def_ref;
        self.cur_cs = save_cur_cs;
        self.scanner_status = save_scanner_status;
        save_stop_at_space = self.stop_at_space;
        self.stop_at_space = false;
        self.begin_name();
        {
            let __for_end_2 = (*self
                .str_start
                .at::<500001>(crate::ix::U(((s).wrapping_add(1i32)) as usize)))
            .wrapping_sub(1i32);
            i = (*self.str_start.at::<500001>(crate::ix::U((s) as usize)));
            while i <= __for_end_2 {
                dummy = self.more_name((*self.str_pool.at::<6250001>(crate::ix::U((i) as usize))));
                i = i.wrapping_add(1);
            }
        }
        self.stop_at_space = save_stop_at_space;
    }

    /// To end a line of text output, we call `print_ln`.
    /// @<Basic print...
    // §57
    pub fn print_ln(&mut self) {
        match self.selector {
            term_and_log => {
                {
                    crate::system::wr_ln(&mut self.term_out);
                }
                {
                    crate::system::wr_ln(&mut self.log_file);
                }
                self.term_offset = 0i32;
                self.file_offset = 0i32;
            }
            log_only => {
                {
                    crate::system::wr_ln(&mut self.log_file);
                }
                self.file_offset = 0i32;
            }
            term_only => {
                {
                    crate::system::wr_ln(&mut self.term_out);
                }
                self.term_offset = 0i32;
            }
            no_print | pseudo | new_string => {}
            _ => {
                crate::system::wr_ln(&mut self.write_file[crate::ix::U((self.selector) as usize)]);
            }
        }
    }

    /// The `print_char` procedure sends one character to the desired destination,
    /// using the `xchr` array to map it into an external character compatible with
    /// `input_ln`. All printing comes through `print_ln` or `print_char`.
    /// @<Basic printing...
    // §58
    pub fn print_char(&mut self, mut s: ASCII_code) {
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        'l_exit_f: {
            if (s == __av_eqtb[crate::ix::U(((29326i32) - 1) as usize)].int()) {
                if (self.selector < pseudo) {
                    {
                        self.print_ln();
                        break 'l_exit_f;
                    }
                }
            }
            match self.selector {
                term_and_log => {
                    {
                        let __w0 = self.xchr[crate::ix::U((s) as usize)];
                        crate::system::wr_char(&mut self.term_out, __w0);
                    }
                    {
                        let __w0 = self.xchr[crate::ix::U((s) as usize)];
                        crate::system::wr_char(&mut self.log_file, __w0);
                    }
                    self.term_offset = (self.term_offset).wrapping_add(1i32);
                    self.file_offset = (self.file_offset).wrapping_add(1i32);
                    if (self.term_offset == self.max_print_line) {
                        {
                            {
                                crate::system::wr_ln(&mut self.term_out);
                            }
                            self.term_offset = 0i32;
                        }
                    }
                    if (self.file_offset == self.max_print_line) {
                        {
                            {
                                crate::system::wr_ln(&mut self.log_file);
                            }
                            self.file_offset = 0i32;
                        }
                    }
                }
                log_only => {
                    {
                        let __w0 = self.xchr[crate::ix::U((s) as usize)];
                        crate::system::wr_char(&mut self.log_file, __w0);
                    }
                    self.file_offset = (self.file_offset).wrapping_add(1i32);
                    if (self.file_offset == self.max_print_line) {
                        self.print_ln();
                    }
                }
                term_only => {
                    {
                        let __w0 = self.xchr[crate::ix::U((s) as usize)];
                        crate::system::wr_char(&mut self.term_out, __w0);
                    }
                    self.term_offset = (self.term_offset).wrapping_add(1i32);
                    if (self.term_offset == self.max_print_line) {
                        self.print_ln();
                    }
                }
                no_print => {}
                pseudo => {
                    if (self.tally < self.trick_count) {
                        self.trick_buf
                            [crate::ix::U(((self.tally).total_mod(self.error_line)) as usize)] = s;
                    }
                }
                new_string => {
                    if (self.pool_ptr < pool_size) {
                        {
                            self.str_pool[crate::ix::U((self.pool_ptr) as usize)] = s;
                            self.pool_ptr = (self.pool_ptr).wrapping_add(1i32);
                        }
                    }
                }
                _ => {
                    let __w0 = self.xchr[crate::ix::U((s) as usize)];
                    crate::system::wr_char(
                        &mut self.write_file[crate::ix::U((self.selector) as usize)],
                        __w0,
                    );
                }
            }
            self.tally = (self.tally).wrapping_add(1i32);
        }
    }

    /// An entire string is output by calling `print`. Note that if we are outputting
    /// the single standard ASCII character \.c, we could call `print("c")`, since
    /// `"c"=99` is the number of a single-character string, as explained above. But
    /// `print_char("c")` is quicker, so \TeX\ goes directly to the `print_char`
    /// routine when it knows that this is safe. (The present implementation
    /// assumes that it is always safe to print a visible ASCII character.)
    /// @<Basic print...
    // §59
    pub fn print(&mut self, mut s: i32) {
        let mut j: pool_pointer = 0; // §59
        let mut nl: i32 = 0; // §59
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        'l_exit_f: {
            if (s >= self.str_ptr) {
                s = 261i32;
            } else {
                if (s < 256i32) {
                    if (s < 0i32) {
                        s = 261i32;
                    } else {
                        {
                            if (((self.selector > pseudo) && (!self.special_printing))
                                && (!self.message_printing))
                            {
                                {
                                    self.print_char(s);
                                    break 'l_exit_f;
                                }
                            }
                            if (s == __av_eqtb[crate::ix::U(((29326i32) - 1) as usize)].int()) {
                                if (self.selector < pseudo) {
                                    {
                                        self.print_ln();
                                        self.no_convert = false;
                                        break 'l_exit_f;
                                    }
                                } else {
                                    if self.message_printing {
                                        {
                                            self.print_char(s);
                                            self.no_convert = false;
                                            break 'l_exit_f;
                                        }
                                    }
                                }
                            }
                            if (((__av_eqtb[crate::ix::U(((29340i32) - 1) as usize)].int() > 0i32)
                                && (!self.no_convert))
                                && ((*self.mubyte_write.at::<256>(crate::ix::U((s) as usize)))
                                    > 0i32))
                            {
                                s = (*self.mubyte_write.at::<256>(crate::ix::U((s) as usize)));
                            } else {
                                if (((*self.xprn.at::<256>(crate::ix::U((s) as usize))) != 0)
                                    || self.special_printing)
                                {
                                    {
                                        self.print_char(s);
                                        self.no_convert = false;
                                        break 'l_exit_f;
                                    }
                                }
                            }
                            self.no_convert = false;
                            nl = __av_eqtb[crate::ix::U(((29326i32) - 1) as usize)].int();
                            __av_eqtb[crate::ix::U(((29326i32) - 1) as usize)]
                                .set_int((1i32).wrapping_neg());
                            j = (*self.str_start.at::<500001>(crate::ix::U((s) as usize)));
                            while (j
                                < (*self
                                    .str_start
                                    .at::<500001>(crate::ix::U(((s).wrapping_add(1i32)) as usize))))
                            {
                                {
                                    self.print_char(
                                        (*self.str_pool.at::<6250001>(crate::ix::U((j) as usize))),
                                    );
                                    j = (j).wrapping_add(1i32);
                                }
                            }
                            __av_eqtb[crate::ix::U(((29326i32) - 1) as usize)].set_int(nl);
                            break 'l_exit_f;
                        }
                    }
                }
            }
            j = (*self.str_start.at::<500001>(crate::ix::U((s) as usize)));
            while (j
                < (*self
                    .str_start
                    .at::<500001>(crate::ix::U(((s).wrapping_add(1i32)) as usize))))
            {
                {
                    self.print_char((*self.str_pool.at::<6250001>(crate::ix::U((j) as usize))));
                    j = (j).wrapping_add(1i32);
                }
            }
        }
    }

    /// Control sequence names, file names, and strings constructed with
    /// \.{\\string} might contain `ASCII_code` values that can't
    /// be printed using `print_char`. Therefore we use `slow_print` for them:
    /// @<Basic print...
    // §60
    pub fn slow_print(&mut self, mut s: i32) {
        let mut j: pool_pointer = 0; // §60
        if ((s >= self.str_ptr) || (s < 256i32)) {
            self.print(s);
        } else {
            {
                j = (*self.str_start.at::<500001>(crate::ix::U((s) as usize)));
                while (j
                    < (*self
                        .str_start
                        .at::<500001>(crate::ix::U(((s).wrapping_add(1i32)) as usize))))
                {
                    {
                        self.print((*self.str_pool.at::<6250001>(crate::ix::U((j) as usize))));
                        j = (j).wrapping_add(1i32);
                    }
                }
            }
        }
    }

    /// The procedure `print_nl` is like `print`, but it makes sure that the
    /// string appears at the beginning of a new line.
    /// @<Basic print...
    // §62
    pub fn print_nl(&mut self, mut s: str_number) {
        if (((self.selector < no_print)
            || ((self.term_offset > 0i32) && (((self.selector) % 2) != 0)))
            || ((self.file_offset > 0i32) && (self.selector >= log_only)))
        {
            self.print_ln();
        }
        self.print(s);
    }

    /// The procedure `print_esc` prints a string that is preceded by
    /// the user's escape character (which is usually a backslash).
    /// @<Basic print...
    // §63
    pub fn print_esc(&mut self, mut s: str_number) {
        let mut c: i32 = 0; // §63
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        // §261
        c = __av_eqtb[crate::ix::U(((29322i32) - 1) as usize)].int();
        // §63
        if (c >= 0i32) {
            if (c < 256i32) {
                self.print(c);
            }
        }
        self.slow_print(s);
    }

    /// An array of digits in the range `0..15` is printed by `print_the_digs`.
    /// @<Basic print...
    // §64
    pub fn print_the_digs(&mut self, mut k: eight_bits) {
        while (k > 0i32) {
            {
                k = (k).wrapping_sub(1i32);
                if ((*self.dig.at::<23>(crate::ix::U((k) as usize))) < 10i32) {
                    self.print_char(
                        (48i32).wrapping_add((*self.dig.at::<23>(crate::ix::U((k) as usize)))),
                    );
                } else {
                    self.print_char(
                        (55i32).wrapping_add((*self.dig.at::<23>(crate::ix::U((k) as usize)))),
                    );
                }
            }
        }
    }

    /// The following procedure, which prints out the decimal representation of a
    /// given integer `n`, has been written carefully so that it works properly
    /// if `n=0` or if `(-n)` would cause overflow. It does not apply `mod` or `div`
    /// to negative arguments, since such operations are not implemented consistently
    /// by all \PASCAL\ compilers.
    /// @<Basic print...
    // §65
    pub fn print_int(&mut self, mut n: longinteger) {
        let mut k: i32 = 0; // §65
        let mut m: longinteger = 0; // §65
        k = 0i32;
        if (n < ((0i32) as i64)) {
            {
                self.print_char(45i32);
                if (n > (((100000000i32).wrapping_neg()) as i64)) {
                    n = (n).wrapping_neg();
                } else {
                    {
                        m = (((1i32).wrapping_neg()) as i64).wrapping_sub(n);
                        n = (m / ((10i32) as i64));
                        m = (m % ((10i32) as i64)).wrapping_add(((1i32) as i64));
                        k = 1i32;
                        if (m < ((10i32) as i64)) {
                            self.dig[crate::ix::U((0i32) as usize)] = ((m) as i32);
                        } else {
                            {
                                self.dig[crate::ix::U((0i32) as usize)] = 0i32;
                                n = (n).wrapping_add(((1i32) as i64));
                            }
                        }
                    }
                }
            }
        }
        loop {
            self.dig[crate::ix::U((k) as usize)] = ((n % ((10i32) as i64)) as i32);
            n = (n / ((10i32) as i64));
            k = (k).wrapping_add(1i32);
            if (n == ((0i32) as i64)) {
                break;
            }
        }
        self.print_the_digs(k);
    }

    /// Single-character control sequences do not need to be looked up in a hash
    /// table, since we can use the character code itself as a direct address.
    /// The procedure `print_cs` prints the name of a control sequence, given
    /// a pointer to its address in `eqtb`. A space is printed after the name
    /// unless it is a single nonletter or an active character. This procedure
    /// might be invoked with invalid data, so it is ``extra robust.'' The
    /// individual characters must be printed one at a time using `print`, since
    /// they may be unprintable.
    /// The conversion from control sequence to byte sequence for enc\TeX is
    /// implemented here. Of course, the simplest way is to implement an array
    /// of string pointers with `hash_size` length, but we assume that only a
    /// few control sequences will need to be converted. So `mubyte_cswrite`,
    /// an array with only 128 items, is used. The items point to the token
    /// lists. First token includes a csname number and the second points the
    /// ...
    // §284
    pub fn print_cs(&mut self, mut p: i32) {
        let mut q: halfword = 0; // §284
        let mut s: str_number = 0; // §284
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            if self.bm_rec_on {
                self.flashtex_bm_print_cs(p);
            }
            if (((self.active_noconvert && (!self.no_convert))
                && (__av_eqtb[crate::ix::U(((p) - 1) as usize)].hh_b0() == let_))
                && (__av_eqtb[crate::ix::U(((p) - 1) as usize)].hh_rh() == 11i32))
            {
                {
                    self.no_convert = true;
                    break 'l_exit_f;
                }
            }
            s = 0i32;
            if (self.cs_converting && (!self.no_convert)) {
                {
                    q = (*self
                        .mubyte_cswrite
                        .at::<128>(crate::ix::U((p % 128i32) as usize)));
                    while (q != null) {
                        if (__av_mem[crate::ix::U((q) as usize)].hh_lh() == p) {
                            {
                                s = __av_mem[crate::ix::U(
                                    (__av_mem[crate::ix::U((q) as usize)].hh_rh()) as usize,
                                )]
                                .hh_lh();
                                q = null;
                            }
                        } else {
                            q = __av_mem[crate::ix::U(
                                (__av_mem[crate::ix::U((q) as usize)].hh_rh()) as usize,
                            )]
                            .hh_rh();
                        }
                    }
                }
            }
            self.no_convert = false;
            if (s > 0i32) {
                self.print(s);
            } else {
                if (p < hash_base) {
                    if (p >= single_base) {
                        if (p == null_cs) {
                            {
                                self.print_esc(589i32);
                                self.print_esc(590i32);
                                self.print_char(32i32);
                            }
                        } else {
                            {
                                self.print_esc((p).wrapping_sub(257i32));
                                if self.intr_rec_on {
                                    self.flashtex_intr_read(
                                        ((cat_code_base).wrapping_add(p)).wrapping_sub(257i32),
                                    );
                                }
                                if (__av_eqtb[crate::ix::U(
                                    ((((cat_code_base).wrapping_add(p)).wrapping_sub(257i32)) - 1)
                                        as usize,
                                )]
                                .hh_rh()
                                    == letter)
                                {
                                    self.print_char(32i32);
                                }
                            }
                        }
                    } else {
                        if (p < active_base) {
                            self.print_esc(591i32);
                        } else {
                            self.print((p).wrapping_sub(1i32));
                        }
                    }
                } else {
                    if (((p >= undefined_control_sequence) && (p <= eqtb_size)) || (p > eqtb_top)) {
                        self.print_esc(591i32);
                    } else {
                        if (((*self.hash.at::<629679>(crate::ix::U(((p) - 514) as usize))).rh()
                            < 0i32)
                            || ((*self.hash.at::<629679>(crate::ix::U(((p) - 514) as usize))).rh()
                                >= self.str_ptr))
                        {
                            self.print_esc(592i32);
                        } else {
                            {
                                if self.intr_rec_on {
                                    if (p >= frozen_null_font) {
                                        if (p < undefined_control_sequence) {
                                            self.flashtex_intr_abort(6i32);
                                        }
                                    }
                                }
                                if ((p >= prim_eqtb_base) && (p < frozen_null_font)) {
                                    self.print_esc(
                                        ((*self.prim.at::<2101>(crate::ix::U(
                                            ((p).wrapping_sub(15526i32)) as usize,
                                        )))
                                        .rh())
                                        .wrapping_sub(1i32),
                                    );
                                } else {
                                    self.print_esc(
                                        (*self
                                            .hash
                                            .at::<629679>(crate::ix::U(((p) - 514) as usize)))
                                        .rh(),
                                    );
                                }
                                self.print_char(32i32);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Here is a similar procedure; it avoids the error checks, and it never
    /// prints a space after the control sequence.
    /// @<Basic printing procedures
    // §285
    pub fn sprint_cs(&mut self, mut p: halfword) {
        if self.bm_rec_on {
            self.flashtex_bm_print_cs(p);
        }
        if (p < hash_base) {
            if (p < single_base) {
                self.print((p).wrapping_sub(1i32));
            } else {
                if (p < null_cs) {
                    self.print_esc((p).wrapping_sub(257i32));
                } else {
                    {
                        self.print_esc(589i32);
                        self.print_esc(590i32);
                    }
                }
            }
        } else {
            if ((p >= prim_eqtb_base) && (p < frozen_null_font)) {
                self.print_esc(
                    ((*self
                        .prim
                        .at::<2101>(crate::ix::U(((p).wrapping_sub(15526i32)) as usize)))
                    .rh())
                    .wrapping_sub(1i32),
                );
            } else {
                self.print_esc((*self.hash.at::<629679>(crate::ix::U(((p) - 514) as usize))).rh());
            }
        }
    }

    /// Conversely, here is a routine that takes three strings and prints a file
    /// name that might have produced them. (The routine is system dependent, because
    /// some operating systems put the file area last instead of first.)
    /// @<Basic printing...
    // §545
    pub fn print_file_name(&mut self, mut n: i32, mut a: i32, mut e: i32) {
        let mut must_quote: bool = false; // §545
        let mut j: pool_pointer = 0; // §545
        must_quote = false;
        if (a != 0i32) {
            {
                j = (*self.str_start.at::<500001>(crate::ix::U((a) as usize)));
                while ((!must_quote)
                    && (j
                        < (*self
                            .str_start
                            .at::<500001>(crate::ix::U(((a).wrapping_add(1i32)) as usize)))))
                {
                    {
                        must_quote =
                            ((*self.str_pool.at::<6250001>(crate::ix::U((j) as usize))) == 32i32);
                        j = (j).wrapping_add(1i32);
                    }
                }
            }
        }
        if (n != 0i32) {
            {
                j = (*self.str_start.at::<500001>(crate::ix::U((n) as usize)));
                while ((!must_quote)
                    && (j
                        < (*self
                            .str_start
                            .at::<500001>(crate::ix::U(((n).wrapping_add(1i32)) as usize)))))
                {
                    {
                        must_quote =
                            ((*self.str_pool.at::<6250001>(crate::ix::U((j) as usize))) == 32i32);
                        j = (j).wrapping_add(1i32);
                    }
                }
            }
        }
        if (e != 0i32) {
            {
                j = (*self.str_start.at::<500001>(crate::ix::U((e) as usize)));
                while ((!must_quote)
                    && (j
                        < (*self
                            .str_start
                            .at::<500001>(crate::ix::U(((e).wrapping_add(1i32)) as usize)))))
                {
                    {
                        must_quote =
                            ((*self.str_pool.at::<6250001>(crate::ix::U((j) as usize))) == 32i32);
                        j = (j).wrapping_add(1i32);
                    }
                }
            }
        }
        if must_quote {
            self.print_char(34i32);
        }
        if (a != 0i32) {
            {
                let __for_end_3 = (*self
                    .str_start
                    .at::<500001>(crate::ix::U(((a).wrapping_add(1i32)) as usize)))
                .wrapping_sub(1i32);
                j = (*self.str_start.at::<500001>(crate::ix::U((a) as usize)));
                while j <= __for_end_3 {
                    if ((*self.str_pool.at::<6250001>(crate::ix::U((j) as usize))) != 34i32) {
                        self.print((*self.str_pool.at::<6250001>(crate::ix::U((j) as usize))));
                    }
                    j = j.wrapping_add(1);
                }
            }
        }
        if (n != 0i32) {
            {
                let __for_end_3 = (*self
                    .str_start
                    .at::<500001>(crate::ix::U(((n).wrapping_add(1i32)) as usize)))
                .wrapping_sub(1i32);
                j = (*self.str_start.at::<500001>(crate::ix::U((n) as usize)));
                while j <= __for_end_3 {
                    if ((*self.str_pool.at::<6250001>(crate::ix::U((j) as usize))) != 34i32) {
                        self.print((*self.str_pool.at::<6250001>(crate::ix::U((j) as usize))));
                    }
                    j = j.wrapping_add(1);
                }
            }
        }
        if (e != 0i32) {
            {
                let __for_end_3 = (*self
                    .str_start
                    .at::<500001>(crate::ix::U(((e).wrapping_add(1i32)) as usize)))
                .wrapping_sub(1i32);
                j = (*self.str_start.at::<500001>(crate::ix::U((e) as usize)));
                while j <= __for_end_3 {
                    if ((*self.str_pool.at::<6250001>(crate::ix::U((j) as usize))) != 34i32) {
                        self.print((*self.str_pool.at::<6250001>(crate::ix::U((j) as usize))));
                    }
                    j = j.wrapping_add(1);
                }
            }
        }
        if must_quote {
            self.print_char(34i32);
        }
    }

    /// \[35] Subroutines for math mode.
    /// In order to convert mlists to hlists, i.e., noads to nodes, we need several
    /// subroutines that are conveniently dealt with now.
    /// Let us first introduce the macros that make it easy to get at the parameters and
    /// other font information. A size code, which is a multiple of 16, is added to a
    /// family number to get an index into the table of internal font numbers
    /// for each combination of family and size.  (Be alert: Size codes get
    /// larger as the type gets smaller.)
    // §876
    pub fn print_size(&mut self, mut s: i32) {
        if (s == text_size) {
            self.print_esc(433i32);
        } else {
            if (s == script_size) {
                self.print_esc(434i32);
            } else {
                self.print_esc(435i32);
            }
        }
    }

    /// Each new type of node that appears in our data structure must be capable
    /// of being displayed, copied, destroyed, and so on. The routines that we
    /// need for write-oriented whatsits are somewhat like those for mark nodes;
    /// other extensions might, of course, involve more subtlety here.
    /// @<Basic printing...
    // §1603
    pub fn print_write_whatsit(&mut self, mut s: str_number, mut p: halfword) {
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        self.print_esc(s);
        if (__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_b0() < 16i32) {
            self.print_int(
                ((__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_b0()) as i64),
            );
        } else {
            if (__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_b0() == 16i32) {
                self.print_char(42i32);
            } else {
                self.print_char(45i32);
            }
        }
        if ((s == 687i32)
            && (__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_b1() != mubyte_zero))
        {
            {
                self.print_char(60i32);
                self.print_int(
                    (((__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_b1())
                        .wrapping_sub(64i32)) as i64),
                );
                self.print_char(62i32);
            }
        }
    }

    /// The `print_sa_num` procedure prints the register number corresponding
    /// to an array element.
    /// @<Basic print...
    // §1823
    pub fn print_sa_num(&mut self, mut q: halfword) {
        let mut n: halfword = 0; // §1823
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if (__av_mem[crate::ix::U((q) as usize)].hh_b0() < dimen_val_limit) {
            n = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_rh();
        } else {
            {
                n = (__av_mem[crate::ix::U((q) as usize)].hh_b0() % 16i32);
                q = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                n = (n).wrapping_add(
                    (16i32).wrapping_mul(__av_mem[crate::ix::U((q) as usize)].hh_b0()),
                );
                q = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                n = (n).wrapping_add(
                    (256i32).wrapping_mul(
                        (__av_mem[crate::ix::U((q) as usize)].hh_b0()).wrapping_add(
                            (16i32).wrapping_mul(
                                __av_mem[crate::ix::U(
                                    (__av_mem[crate::ix::U((q) as usize)].hh_rh()) as usize,
                                )]
                                .hh_b0(),
                            ),
                        ),
                    ),
                );
            }
        }
        self.print_int(((n) as i64));
    }

    /// Auxiliary functions/procedures for enc\TeX{} (by Petr Olsak) follow.
    /// These functions implement the \.{\\mubyte} code to convert
    /// the multibytes in `buffer` to one byte or to one control
    /// sequence. These functions manipulate a mubyte tree: each node of
    /// this tree is token list with n+1 tokens (first token consist the byte
    /// from the byte sequence itself and the other tokens point to the
    /// branches). If you travel from root of the tree to a leaf then you
    /// find exactly one byte sequence which we have to convert to one byte or
    /// control sequence. There are two variants of the leaf: the ``definitive
    /// end'' or the ``middle leaf'' if a longer byte sequence exists and the mubyte
    /// tree continues under this leaf. First variant is implemented as one
    /// memory word where the link part includes the token to
    /// which we have to convert and type part includes the number 60 (normal
    /// conversion) or 1..52 (insert the control sequence).
    /// ...
    // §1872
    #[inline(never)]
    pub fn read_buffer_slow(&mut self, i: &mut i32) -> ASCII_code {
        let mut read_buffer_slow: ASCII_code = 0;
        let mut p: halfword = 0; // §1872
        let mut last_found: i32 = 0; // §1872
        let mut last_type: i32 = 0; // §1872
        let mut read_buffer: ASCII_code = 0; // §1872
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        // goto labels: restart, continue, found, exit
        let mut __goto_1: i32 = 0;
        'l_dispatch_1: loop {
            if __goto_1 <= 0 {
                self.mubyte_skip = 0i32;
                self.mubyte_token = 0i32;
                read_buffer = (*self.buffer.at::<200001>(crate::ix::U((*i) as usize)));
                if (__av_eqtb[crate::ix::U(((29338i32) - 1) as usize)].int() == 0i32) {
                    {
                        if (self.mubyte_keep > 0i32) {
                            self.mubyte_keep = 0i32;
                        }
                        {
                            __goto_1 = 4;
                            continue 'l_dispatch_1;
                        }
                    }
                }
                last_found = (2i32).wrapping_neg();
                if (((*i) == self.cur_input.start_field) && (!self.mubyte_start)) {
                    {
                        self.mubyte_keep = 0i32;
                        if ((__av_eqtb[crate::ix::U(((29325i32) - 1) as usize)].int() >= 0i32)
                            && (__av_eqtb[crate::ix::U(((29325i32) - 1) as usize)].int() < 256i32))
                        {
                            if ((*self.mubyte_read.at::<256>(crate::ix::U(
                                (__av_eqtb[crate::ix::U(((29325i32) - 1) as usize)].int()) as usize,
                            ))) != null)
                            {
                                {
                                    self.mubyte_start = true;
                                    self.mubyte_skip = (1i32).wrapping_neg();
                                    p = (*self.mubyte_read.at::<256>(crate::ix::U(
                                        (__av_eqtb[crate::ix::U(((29325i32) - 1) as usize)].int())
                                            as usize,
                                    )));
                                    {
                                        __goto_1 = 2;
                                        continue 'l_dispatch_1;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if __goto_1 <= 1 {
                // restart
                self.mubyte_start = false;
                if (((*self.mubyte_read.at::<256>(crate::ix::U(
                    (*self.buffer.at::<200001>(crate::ix::U((*i) as usize))) as usize,
                ))) == null)
                    || (self.mubyte_keep > 0i32))
                {
                    {
                        if (self.mubyte_keep > 0i32) {
                            self.mubyte_keep = (self.mubyte_keep).wrapping_sub(1i32);
                        }
                        {
                            __goto_1 = 4;
                            continue 'l_dispatch_1;
                        }
                    }
                }
                p = (*self.mubyte_read.at::<256>(crate::ix::U(
                    (*self.buffer.at::<200001>(crate::ix::U((*i) as usize))) as usize,
                )));
            }
            if __goto_1 <= 2 {
                // continue
                if (__av_mem[crate::ix::U((p) as usize)].hh_b0() >= 64i32) {
                    {
                        last_type =
                            (__av_mem[crate::ix::U((p) as usize)].hh_b0()).wrapping_sub(64i32);
                        p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                        self.mubyte_token = __av_mem[crate::ix::U((p) as usize)].hh_lh();
                        last_found = self.mubyte_skip;
                    }
                } else {
                    if (__av_mem[crate::ix::U((p) as usize)].hh_b0() > 0i32) {
                        {
                            last_type = __av_mem[crate::ix::U((p) as usize)].hh_b0();
                            self.mubyte_token = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                            {
                                __goto_1 = 3;
                                continue 'l_dispatch_1;
                            }
                        }
                    }
                }
                self.mubyte_skip = (self.mubyte_skip).wrapping_add(1i32);
                if ((*i).wrapping_add(self.mubyte_skip) > self.cur_input.limit_field) {
                    {
                        self.mubyte_skip = 0i32;
                        if self.mubyte_start {
                            {
                                __goto_1 = 1;
                                continue 'l_dispatch_1;
                            }
                        }
                        {
                            __goto_1 = 4;
                            continue 'l_dispatch_1;
                        }
                    }
                }
                loop {
                    p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                    if (__av_mem
                        [crate::ix::U((__av_mem[crate::ix::U((p) as usize)].hh_lh()) as usize)]
                    .hh_b1()
                        == (*self.buffer.at::<200001>(crate::ix::U(
                            ((*i).wrapping_add(self.mubyte_skip)) as usize,
                        ))))
                    {
                        {
                            p = __av_mem[crate::ix::U((p) as usize)].hh_lh();
                            {
                                __goto_1 = 2;
                                continue 'l_dispatch_1;
                            }
                        }
                    }
                    if (__av_mem[crate::ix::U((p) as usize)].hh_rh() == null) {
                        break;
                    }
                }
                self.mubyte_skip = 0i32;
                if self.mubyte_start {
                    {
                        __goto_1 = 1;
                        continue 'l_dispatch_1;
                    }
                }
                if (last_found == (2i32).wrapping_neg()) {
                    {
                        __goto_1 = 4;
                        continue 'l_dispatch_1;
                    }
                }
                self.mubyte_skip = last_found;
            }
            if __goto_1 <= 3 {
                // found
                if (self.mubyte_token < 256i32) {
                    {
                        read_buffer = self.mubyte_token;
                        self.mubyte_token = 0i32;
                        (*i) = (*i).wrapping_add(self.mubyte_skip);
                        if (self.mubyte_start && ((*i) >= self.cur_input.start_field)) {
                            self.mubyte_start = false;
                        }
                        {
                            __goto_1 = 4;
                            continue 'l_dispatch_1;
                        }
                    }
                } else {
                    {
                        read_buffer = 0i32;
                        if (last_type == 60i32) {
                            (*i) = (*i).wrapping_add(self.mubyte_skip);
                        } else {
                            {
                                (*i) = (*i).wrapping_sub(1i32);
                                self.mubyte_keep = last_type;
                                if ((*i) < self.cur_input.start_field) {
                                    self.mubyte_start = true;
                                }
                                if (last_type == 52i32) {
                                    self.mubyte_keep = 10000i32;
                                }
                                if (last_type == 51i32) {
                                    self.mubyte_keep = (self.mubyte_skip).wrapping_add(1i32);
                                }
                                self.mubyte_skip = (1i32).wrapping_neg();
                            }
                        }
                        if (self.mubyte_start && ((*i) >= self.cur_input.start_field)) {
                            self.mubyte_start = false;
                        }
                        {
                            __goto_1 = 4;
                            continue 'l_dispatch_1;
                        }
                    }
                }
            }
            if __goto_1 <= 4 {
                // exit
                read_buffer_slow = read_buffer;
            }
            break 'l_dispatch_1;
        }
        read_buffer_slow
    }

    /// Auxiliary functions/procedures for enc\TeX{} (by Petr Olsak) follow.
    /// These functions implement the \.{\\mubyte} code to convert
    /// the multibytes in `buffer` to one byte or to one control
    /// sequence. These functions manipulate a mubyte tree: each node of
    /// this tree is token list with n+1 tokens (first token consist the byte
    /// from the byte sequence itself and the other tokens point to the
    /// branches). If you travel from root of the tree to a leaf then you
    /// find exactly one byte sequence which we have to convert to one byte or
    /// control sequence. There are two variants of the leaf: the ``definitive
    /// end'' or the ``middle leaf'' if a longer byte sequence exists and the mubyte
    /// tree continues under this leaf. First variant is implemented as one
    /// memory word where the link part includes the token to
    /// which we have to convert and type part includes the number 60 (normal
    /// conversion) or 1..52 (insert the control sequence).
    /// ...
    // §1872
    #[inline(always)]
    pub fn read_buffer(&mut self, i: &mut i32) -> ASCII_code {
        let mut read_buffer: ASCII_code = 0;
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        if (__av_eqtb[crate::ix::U(((29338i32) - 1) as usize)].int() == 0i32) {
            {
                self.mubyte_skip = 0i32;
                self.mubyte_token = 0i32;
                if (self.mubyte_keep > 0i32) {
                    self.mubyte_keep = 0i32;
                }
                read_buffer = (*self.buffer.at::<200001>(crate::ix::U((*i) as usize)));
            }
        } else {
            read_buffer = {
                let mut __f0 = ::core::mem::take(&mut (*i));
                let __r = self.read_buffer_slow(&mut __f0);
                (*i) = __f0;
                __r
            };
        }
        read_buffer
    }

    /// The `print_buffer` procedure prints one character from `buffer`[`i`].
    /// It also increases `i` to the next character in the buffer.
    /// @<Basic printing...
    // §1874
    pub fn print_buffer(&mut self, i: &mut i32) {
        let mut c: ASCII_code = 0; // §1874
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        if (__av_eqtb[crate::ix::U(((29338i32) - 1) as usize)].int() == 0i32) {
            self.print((*self.buffer.at::<200001>(crate::ix::U((*i) as usize))));
        } else {
            if (__av_eqtb[crate::ix::U(((29340i32) - 1) as usize)].int() > 0i32) {
                self.print_char((*self.buffer.at::<200001>(crate::ix::U((*i) as usize))));
            } else {
                {
                    c = {
                        let mut __f0 = ::core::mem::take(&mut (*i));
                        let __r = self.read_buffer(&mut __f0);
                        (*i) = __f0;
                        __r
                    };
                    if (self.mubyte_token > 0i32) {
                        self.print_cs((self.mubyte_token).wrapping_sub(4095i32));
                    } else {
                        self.print(c);
                    }
                }
            }
        }
        (*i) = (*i).wrapping_add(1i32);
    }

    /// A helper for printing file:line:error style messages.  Look for a
    /// filename in `full_source_filename_stack`, and if we fail to find
    /// one fall back on the non-file:line:error style.
    /// @<Basic print...
    // §1940
    pub fn print_file_line(&mut self) {
        let mut level: i32 = 0; // §1940
        level = self.in_open;
        while ((level > 0i32)
            && ((*self
                .full_source_filename_stack
                .at::<16>(crate::ix::U((level) as usize)))
                == 0i32))
        {
            level = (level).wrapping_sub(1i32);
        }
        if (level == 0i32) {
            self.print_nl(264i32);
        } else {
            {
                self.print_nl(345i32);
                self.print(
                    (*self
                        .full_source_filename_stack
                        .at::<16>(crate::ix::U((level) as usize))),
                );
                self.print(58i32);
                self.ls_print_level(level);
                if (level == self.in_open) {
                    self.print_int(((self.line) as i64));
                } else {
                    self.print_int(
                        ((*self
                            .line_stack
                            .at::<15>(crate::ix::U((((level).wrapping_add(1i32)) - 1) as usize)))
                            as i64),
                    );
                }
                self.print(660i32);
            }
        }
    }

    /// The `jump_out` procedure just cuts across all active procedure levels and
    /// goes to `end_of_TEX`. This is the only nontrivial `@!goto` statement in the
    /// whole program. It is used when there is no recovery from a particular error.
    /// Some \PASCAL\ compilers do not implement non-local `goto` statements.
    /// In such cases the body of `jump_out` should simply be
    /// ``close_files_and_terminate`;\thinspace' followed by a call on some system
    /// procedure that quietly terminates the program.
    /// @<Error hand...
    // §81
    pub fn jump_out(&mut self) {
        crate::system::end_of_TEX(self);
    }

    /// Here now is the general `error` routine.
    /// @<Error hand...
    // §82
    pub fn error(&mut self) {
        let mut c: ASCII_code = 0; // §82
        let mut s1: i32 = 0; // §82
        let mut s2: i32 = 0; // §82
        let mut s3: i32 = 0; // §82
        let mut s4: i32 = 0; // §82
        'l_exit_f: {
            if (self.history < error_message_issued) {
                self.history = error_message_issued;
            }
            self.dg_error();
            self.print_char(46i32);
            self.show_context();
            if self.halt_on_error_p {
                {
                    if self.halting_on_error_p {
                        self.do_final_end();
                    }
                    self.halting_on_error_p = true;
                    // §90
                    if (self.interaction > batch_mode) {
                        self.selector = (self.selector).wrapping_sub(1i32);
                    }
                    if self.use_err_help {
                        {
                            self.print_ln();
                            self.give_err_help();
                        }
                    } else {
                        while (self.help_ptr > 0i32) {
                            {
                                self.help_ptr = (self.help_ptr).wrapping_sub(1i32);
                                self.print_nl(
                                    (*self
                                        .help_line
                                        .at::<6>(crate::ix::U((self.help_ptr) as usize))),
                                );
                            }
                        }
                    }
                    self.print_ln();
                    if (self.interaction > batch_mode) {
                        self.selector = (self.selector).wrapping_add(1i32);
                    }
                    self.print_ln();
                    // §82
                    self.history = fatal_error_stop;
                    self.jump_out();
                }
            }
            if self.intr_rec_on {
                self.flashtex_intr_abort(5i32);
            }
            if (self.interaction == error_stop_mode) {
                // §83
                while true {
                    {
                        'l_continue_b: loop {
                            if (self.interaction != error_stop_mode) {
                                break 'l_exit_f;
                            }
                            self.clear_for_error_prompt();
                            {
                                self.print(266i32);
                                self.term_input();
                            }
                            if (self.last == self.first) {
                                break 'l_exit_f;
                            }
                            c = (*self
                                .buffer
                                .at::<200001>(crate::ix::U((self.first) as usize)));
                            if (c >= 97i32) {
                                c = (c).wrapping_sub(32i32);
                            }
                            // §84
                            match c {
                                48 | 49 | 50 | 51 | 52 | 53 | 54 | 55 | 56 | 57 => {
                                    if self.deletions_allowed {
                                        // §88
                                        {
                                            s1 = self.cur_tok;
                                            s2 = self.cur_cmd;
                                            s3 = self.cur_chr;
                                            s4 = self.align_state;
                                            self.align_state = 1000000i32;
                                            self.OK_to_interrupt = false;
                                            if (((self.last > (self.first).wrapping_add(1i32))
                                                && ((*self.buffer.at::<200001>(crate::ix::U(
                                                    ((self.first).wrapping_add(1i32)) as usize,
                                                ))) >= 48i32))
                                                && ((*self.buffer.at::<200001>(crate::ix::U(
                                                    ((self.first).wrapping_add(1i32)) as usize,
                                                ))) <= 57i32))
                                            {
                                                c = (((c).wrapping_mul(10i32)).wrapping_add(
                                                    (*self.buffer.at::<200001>(crate::ix::U(
                                                        ((self.first).wrapping_add(1i32)) as usize,
                                                    ))),
                                                ))
                                                .wrapping_sub((48i32).wrapping_mul(11i32));
                                            } else {
                                                c = (c).wrapping_sub(48i32);
                                            }
                                            while (c > 0i32) {
                                                {
                                                    self.get_token();
                                                    c = (c).wrapping_sub(1i32);
                                                }
                                            }
                                            self.cur_tok = s1;
                                            self.cur_cmd = s2;
                                            self.cur_chr = s3;
                                            self.align_state = s4;
                                            self.OK_to_interrupt = true;
                                            {
                                                self.help_ptr = 2i32;
                                                self.help_line[crate::ix::U((1i32) as usize)] =
                                                    279i32;
                                                self.help_line[crate::ix::U((0i32) as usize)] =
                                                    280i32;
                                            }
                                            self.show_context();
                                            continue 'l_continue_b;
                                        }
                                    }
                                }
                                69 => {
                                    // §84
                                    if (self.base_ptr > 0i32) {
                                        if ((*self
                                            .input_stack
                                            .at::<10001>(crate::ix::U((self.base_ptr) as usize)))
                                        .name_field
                                            >= 256i32)
                                        {
                                            {
                                                self.edit_name_start =
                                                    (*self.str_start.at::<500001>(crate::ix::U(
                                                        ((*self.input_stack.at::<10001>(
                                                            crate::ix::U((self.base_ptr) as usize),
                                                        ))
                                                        .name_field)
                                                            as usize,
                                                    )));
                                                self.edit_name_length = (*self
                                                    .str_start
                                                    .at::<500001>(crate::ix::U(
                                                        (((*self.input_stack.at::<10001>(
                                                            crate::ix::U((self.base_ptr) as usize),
                                                        ))
                                                        .name_field)
                                                            .wrapping_add(1i32))
                                                            as usize,
                                                    )))
                                                .wrapping_sub(
                                                    (*self.str_start.at::<500001>(crate::ix::U(
                                                        ((*self.input_stack.at::<10001>(
                                                            crate::ix::U((self.base_ptr) as usize),
                                                        ))
                                                        .name_field)
                                                            as usize,
                                                    ))),
                                                );
                                                self.edit_line = self.line;
                                                self.ls_print_level(self.in_open);
                                                self.jump_out();
                                            }
                                        }
                                    }
                                }
                                72 => {
                                    // §89
                                    {
                                        if self.use_err_help {
                                            {
                                                self.give_err_help();
                                                self.use_err_help = false;
                                            }
                                        } else {
                                            {
                                                if (self.help_ptr == 0i32) {
                                                    {
                                                        self.help_ptr = 2i32;
                                                        self.help_line
                                                            [crate::ix::U((1i32) as usize)] =
                                                            281i32;
                                                        self.help_line
                                                            [crate::ix::U((0i32) as usize)] =
                                                            282i32;
                                                    }
                                                }
                                                loop {
                                                    self.help_ptr =
                                                        (self.help_ptr).wrapping_sub(1i32);
                                                    self.print(
                                                        (*self.help_line.at::<6>(crate::ix::U(
                                                            (self.help_ptr) as usize,
                                                        ))),
                                                    );
                                                    self.print_ln();
                                                    if (self.help_ptr == 0i32) {
                                                        break;
                                                    }
                                                }
                                            }
                                        }
                                        {
                                            self.help_ptr = 4i32;
                                            self.help_line[crate::ix::U((3i32) as usize)] = 283i32;
                                            self.help_line[crate::ix::U((2i32) as usize)] = 282i32;
                                            self.help_line[crate::ix::U((1i32) as usize)] = 284i32;
                                            self.help_line[crate::ix::U((0i32) as usize)] = 285i32;
                                        }
                                        continue 'l_continue_b;
                                    }
                                }
                                73 => {
                                    // §87
                                    {
                                        self.begin_file_reading();
                                        if (self.last > (self.first).wrapping_add(1i32)) {
                                            {
                                                self.cur_input.loc_field =
                                                    (self.first).wrapping_add(1i32);
                                                self.buffer[crate::ix::U((self.first) as usize)] =
                                                    32i32;
                                            }
                                        } else {
                                            {
                                                {
                                                    self.print(278i32);
                                                    self.term_input();
                                                }
                                                self.cur_input.loc_field = self.first;
                                            }
                                        }
                                        self.first = self.last;
                                        self.cur_input.limit_field = (self.last).wrapping_sub(1i32);
                                        break 'l_exit_f;
                                    }
                                }
                                81 | 82 | 83 => {
                                    // §86
                                    {
                                        self.error_count = 0i32;
                                        self.interaction =
                                            ((batch_mode).wrapping_add(c)).wrapping_sub(81i32);
                                        self.print(273i32);
                                        match c {
                                            81 => {
                                                self.print_esc(274i32);
                                                self.selector = (self.selector).wrapping_sub(1i32);
                                            }
                                            82 => {
                                                self.print_esc(275i32);
                                            }
                                            83 => {
                                                self.print_esc(276i32);
                                            }
                                            _ => {}
                                        }
                                        self.print(277i32);
                                        self.print_ln();
                                        crate::system::break_out(&mut self.term_out);
                                        break 'l_exit_f;
                                    }
                                }
                                88 => {
                                    // §84
                                    {
                                        self.interaction = scroll_mode;
                                        self.jump_out();
                                    }
                                }
                                _ => {}
                            }
                            // §85
                            {
                                self.print(267i32);
                                self.print_nl(268i32);
                                self.print_nl(269i32);
                                if (self.base_ptr > 0i32) {
                                    if ((*self
                                        .input_stack
                                        .at::<10001>(crate::ix::U((self.base_ptr) as usize)))
                                    .name_field
                                        >= 256i32)
                                    {
                                        self.print(270i32);
                                    }
                                }
                                if self.deletions_allowed {
                                    self.print_nl(271i32);
                                }
                                self.print_nl(272i32);
                            }
                            break 'l_continue_b;
                        }
                    }
                }
            }
            // §82
            self.error_count = (self.error_count).wrapping_add(1i32);
            if (self.error_count == 100i32) {
                {
                    self.print_nl(265i32);
                    self.history = fatal_error_stop;
                    self.jump_out();
                }
            }
            // §90
            if (self.interaction > batch_mode) {
                self.selector = (self.selector).wrapping_sub(1i32);
            }
            if self.use_err_help {
                {
                    self.print_ln();
                    self.give_err_help();
                }
            } else {
                while (self.help_ptr > 0i32) {
                    {
                        self.help_ptr = (self.help_ptr).wrapping_sub(1i32);
                        self.print_nl(
                            (*self
                                .help_line
                                .at::<6>(crate::ix::U((self.help_ptr) as usize))),
                        );
                    }
                }
            }
            self.print_ln();
            if (self.interaction > batch_mode) {
                self.selector = (self.selector).wrapping_add(1i32);
            }
            self.print_ln();
        }
        // §82
    }

    /// The following procedure prints \TeX's last words before dying.
    // §93
    pub fn fatal_error(&mut self, mut s: str_number) {
        self.normalize_selector();
        {
            self.dg_mark();
            if (self.interaction == error_stop_mode) {}
            if self.file_line_error_style_p {
                self.print_file_line();
            } else {
                self.print_nl(264i32);
            }
            self.print(287i32);
        }
        {
            self.help_ptr = 1i32;
            self.help_line[crate::ix::U((0i32) as usize)] = s;
        }
        {
            if (self.interaction == error_stop_mode) {
                self.interaction = scroll_mode;
            }
            if self.log_opened {
                self.error();
            }
            self.history = fatal_error_stop;
            self.jump_out();
        }
    }

    /// Here is the most dreaded error message.
    /// @<Error hand...
    // §94
    pub fn overflow(&mut self, mut s: str_number, mut n: i32) {
        self.normalize_selector();
        {
            self.dg_mark();
            if (self.interaction == error_stop_mode) {}
            if self.file_line_error_style_p {
                self.print_file_line();
            } else {
                self.print_nl(264i32);
            }
            self.print(288i32);
        }
        self.print(s);
        self.print_char(61i32);
        self.print_int(((n) as i64));
        self.print_char(93i32);
        {
            self.help_ptr = 2i32;
            self.help_line[crate::ix::U((1i32) as usize)] = 289i32;
            self.help_line[crate::ix::U((0i32) as usize)] = 290i32;
        }
        {
            if (self.interaction == error_stop_mode) {
                self.interaction = scroll_mode;
            }
            if self.log_opened {
                self.error();
            }
            self.history = fatal_error_stop;
            self.jump_out();
        }
    }

    /// The program might sometime run completely amok, at which point there is
    /// no choice but to stop. If no previous error has been detected, that's bad
    /// news; a message is printed that is really intended for the \TeX\
    /// maintenance person instead of the user (unless the user has been
    /// particularly diabolical).  The index entries for `this can't happen' may
    /// help to pinpoint the problem.
    /// @<Error hand...
    // §95
    pub fn confusion(&mut self, mut s: str_number) {
        self.normalize_selector();
        if (self.history < error_message_issued) {
            {
                {
                    self.dg_mark();
                    if (self.interaction == error_stop_mode) {}
                    if self.file_line_error_style_p {
                        self.print_file_line();
                    } else {
                        self.print_nl(264i32);
                    }
                    self.print(291i32);
                }
                self.print(s);
                self.print_char(41i32);
                {
                    self.help_ptr = 1i32;
                    self.help_line[crate::ix::U((0i32) as usize)] = 292i32;
                }
            }
        } else {
            {
                {
                    self.dg_mark();
                    if (self.interaction == error_stop_mode) {}
                    if self.file_line_error_style_p {
                        self.print_file_line();
                    } else {
                        self.print_nl(264i32);
                    }
                    self.print(293i32);
                }
                {
                    self.help_ptr = 2i32;
                    self.help_line[crate::ix::U((1i32) as usize)] = 294i32;
                    self.help_line[crate::ix::U((0i32) as usize)] = 295i32;
                }
            }
        }
        {
            if (self.interaction == error_stop_mode) {
                self.interaction = scroll_mode;
            }
            if self.log_opened {
                self.error();
            }
            self.history = fatal_error_stop;
            self.jump_out();
        }
    }

    /// Once a sequence of characters has been appended to `str_pool`, it
    /// officially becomes a string when the function `make_string` is called.
    /// This function returns the identification number of the new string as its
    /// value.
    // §43
    pub fn make_string(&mut self) -> str_number {
        let mut make_string: str_number = 0;
        if (self.str_ptr == max_strings) {
            self.overflow(260i32, (max_strings).wrapping_sub(self.init_str_ptr));
        }
        self.str_ptr = (self.str_ptr).wrapping_add(1i32);
        {
            let __ix36 = self.str_ptr;
            let __v37 = self.pool_ptr;
            self.str_start[crate::ix::U((__ix36) as usize)] = __v37;
        }
        make_string = (self.str_ptr).wrapping_sub(1i32);
        make_string
    }

    /// The following subroutine compares string `s` with another string of the
    /// same length that appears in `buffer` starting at position `k`;
    /// the result is `true` if and only if the strings are equal.
    /// Empirical tests indicate that `str_eq_buf` is used in such a way that
    /// it tends to return `true` about 80 percent of the time.
    // §45
    pub fn str_eq_buf(&mut self, mut s: str_number, mut k: i32) -> bool {
        let mut str_eq_buf: bool = false;
        let mut j: pool_pointer = 0; // §45
        let mut result: bool = false; // §45
        'l_not_found_f: {
            j = (*self.str_start.at::<500001>(crate::ix::U((s) as usize)));
            while (j
                < (*self
                    .str_start
                    .at::<500001>(crate::ix::U(((s).wrapping_add(1i32)) as usize))))
            {
                {
                    if ((*self.str_pool.at::<6250001>(crate::ix::U((j) as usize)))
                        != (*self.buffer.at::<200001>(crate::ix::U((k) as usize))))
                    {
                        {
                            result = false;
                            break 'l_not_found_f;
                        }
                    }
                    j = (j).wrapping_add(1i32);
                    k = (k).wrapping_add(1i32);
                }
            }
            result = true;
        }
        str_eq_buf = result;
        str_eq_buf
    }

    /// Here is a similar routine, but it compares two strings in the string pool,
    /// and it does not assume that they have the same length.
    // §46
    pub fn str_eq_str(&mut self, mut s: str_number, mut t: str_number) -> bool {
        let mut str_eq_str: bool = false;
        let mut j: pool_pointer = 0; // §46
        let mut k: pool_pointer = 0; // §46
        let mut result: bool = false; // §46
        'l_not_found_f: {
            result = false;
            if ((*self
                .str_start
                .at::<500001>(crate::ix::U(((s).wrapping_add(1i32)) as usize)))
            .wrapping_sub((*self.str_start.at::<500001>(crate::ix::U((s) as usize))))
                != (*self
                    .str_start
                    .at::<500001>(crate::ix::U(((t).wrapping_add(1i32)) as usize)))
                .wrapping_sub((*self.str_start.at::<500001>(crate::ix::U((t) as usize)))))
            {
                break 'l_not_found_f;
            }
            j = (*self.str_start.at::<500001>(crate::ix::U((s) as usize)));
            k = (*self.str_start.at::<500001>(crate::ix::U((t) as usize)));
            while (j
                < (*self
                    .str_start
                    .at::<500001>(crate::ix::U(((s).wrapping_add(1i32)) as usize))))
            {
                {
                    if ((*self.str_pool.at::<6250001>(crate::ix::U((j) as usize)))
                        != (*self.str_pool.at::<6250001>(crate::ix::U((k) as usize))))
                    {
                        break 'l_not_found_f;
                    }
                    j = (j).wrapping_add(1i32);
                    k = (k).wrapping_add(1i32);
                }
            }
            result = true;
        }
        str_eq_str = result;
        str_eq_str
    }

    /// tex.ch's string recycling routines (its part \.{[54/web2c-string]}).
    /// \TeX{} uses 2 upto 4 {\it new\/} strings when scanning a filename in an
    /// \.{\\input}, \.{\\openin}, or \.{\\openout} operation.  These strings are
    /// normally lost because the reference to them are not saved after finishing
    /// the operation.  `search_string` searches through the string pool for the
    /// given string and returns either 0 or the found string number.
    /// @<Declare additional routines for string recycling
    // §1893
    pub fn search_string(&mut self, mut search: str_number) -> str_number {
        let mut search_string: str_number = 0;
        let mut result: str_number = 0; // §1893
        let mut len: i32 = 0; // §1893
        'l_found_f: {
            result = 0i32;
            len = (*self
                .str_start
                .at::<500001>(crate::ix::U(((search).wrapping_add(1i32)) as usize)))
            .wrapping_sub((*self.str_start.at::<500001>(crate::ix::U((search) as usize))));
            if (len == 0i32) {
                {
                    result = 345i32;
                    break 'l_found_f;
                }
            } else {
                result = self.flashtex_search_pool(search, len);
            }
        }
        search_string = result;
        search_string
    }

    /// The following routine is a variant of `make_string`.  It searches
    /// the whole string pool for a string equal to the string currently built
    /// and returns a found string.  Otherwise a new string is created and
    /// returned.  Be cautious, you can not apply `flush_string` to a replaced
    /// string!
    /// @<Declare additional routines for string recycling
    // §1894
    pub fn slow_make_string(&mut self) -> str_number {
        let mut slow_make_string: str_number = 0;
        let mut s: str_number = 0; // §1894
        let mut t: str_number = 0; // §1894
        'l_exit_f: {
            t = self.make_string();
            s = self.search_string(t);
            if (s > 0i32) {
                {
                    {
                        self.str_ptr = (self.str_ptr).wrapping_sub(1i32);
                        self.pool_ptr = (*self
                            .str_start
                            .at::<500001>(crate::ix::U((self.str_ptr) as usize)));
                    }
                    slow_make_string = s;
                    break 'l_exit_f;
                }
            }
            slow_make_string = t;
        }
        slow_make_string
    }

    /// The initial values of `str_pool`, `str_start`, `pool_ptr`,
    /// and `str_ptr` are computed by the \.{INITEX} program, based in part
    /// on the information that \.{WEB} has output while processing \TeX.
    // §47
    pub fn get_strings_started(&mut self) -> bool {
        let mut get_strings_started: bool = false;
        let mut k: i32 = 0; // §47
        let mut l: i32 = 0; // §47
        let mut m: u8 = 0; // §47
        let mut n: u8 = 0; // §47
        let mut g: str_number = 0; // §47
        let mut a: i32 = 0; // §47
        let mut c: bool = false; // §47
        'l_exit_f: {
            self.pool_ptr = 0i32;
            self.str_ptr = 0i32;
            self.str_start[crate::ix::U((0i32) as usize)] = 0i32;
            // §48
            {
                let __for_end_3 = 255i32;
                k = 0i32;
                while k <= __for_end_3 {
                    {
                        if ((k < 32i32) || (k > 126i32)) {
                            {
                                {
                                    self.str_pool[crate::ix::U((self.pool_ptr) as usize)] = 94i32;
                                    self.pool_ptr = (self.pool_ptr).wrapping_add(1i32);
                                }
                                {
                                    self.str_pool[crate::ix::U((self.pool_ptr) as usize)] = 94i32;
                                    self.pool_ptr = (self.pool_ptr).wrapping_add(1i32);
                                }
                                if (k < 64i32) {
                                    {
                                        self.str_pool[crate::ix::U((self.pool_ptr) as usize)] =
                                            (k).wrapping_add(64i32);
                                        self.pool_ptr = (self.pool_ptr).wrapping_add(1i32);
                                    }
                                } else {
                                    if (k < 128i32) {
                                        {
                                            self.str_pool[crate::ix::U((self.pool_ptr) as usize)] =
                                                (k).wrapping_sub(64i32);
                                            self.pool_ptr = (self.pool_ptr).wrapping_add(1i32);
                                        }
                                    } else {
                                        {
                                            l = (k / 16i32);
                                            if (l < 10i32) {
                                                {
                                                    self.str_pool
                                                        [crate::ix::U((self.pool_ptr) as usize)] =
                                                        (l).wrapping_add(48i32);
                                                    self.pool_ptr =
                                                        (self.pool_ptr).wrapping_add(1i32);
                                                }
                                            } else {
                                                {
                                                    self.str_pool
                                                        [crate::ix::U((self.pool_ptr) as usize)] =
                                                        (l).wrapping_add(87i32);
                                                    self.pool_ptr =
                                                        (self.pool_ptr).wrapping_add(1i32);
                                                }
                                            }
                                            l = (k % 16i32);
                                            if (l < 10i32) {
                                                {
                                                    self.str_pool
                                                        [crate::ix::U((self.pool_ptr) as usize)] =
                                                        (l).wrapping_add(48i32);
                                                    self.pool_ptr =
                                                        (self.pool_ptr).wrapping_add(1i32);
                                                }
                                            } else {
                                                {
                                                    self.str_pool
                                                        [crate::ix::U((self.pool_ptr) as usize)] =
                                                        (l).wrapping_add(87i32);
                                                    self.pool_ptr =
                                                        (self.pool_ptr).wrapping_add(1i32);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        } else {
                            {
                                self.str_pool[crate::ix::U((self.pool_ptr) as usize)] = k;
                                self.pool_ptr = (self.pool_ptr).wrapping_add(1i32);
                            }
                        }
                        g = self.make_string();
                    }
                    k = k.wrapping_add(1);
                }
            }
            // §51
            crate::system::copy_str(&mut self.name_of_file, pool_name);
            if {
                let mut __f0 = ::core::mem::take(&mut self.pool_file);
                let __r = self.a_open_in(&mut __f0);
                self.pool_file = __f0;
                __r
            } {
                {
                    c = false;
                    loop {
                        // §52
                        {
                            if crate::system::eof(&self.pool_file) {
                                {
                                    {
                                        crate::system::wr_str(
                                            &mut self.term_out,
                                            "! TEX.POOL has no check sum.",
                                        );
                                        crate::system::wr_ln(&mut self.term_out);
                                    }
                                    {
                                        let mut __f0 = ::core::mem::take(&mut self.pool_file);
                                        let __r = self.a_close(&mut __f0);
                                        self.pool_file = __f0;
                                        __r
                                    };
                                    get_strings_started = false;
                                    break 'l_exit_f;
                                }
                            }
                            m = crate::system::read_char(&mut self.pool_file);
                            n = crate::system::read_char(&mut self.pool_file);
                            if (m == b'*') {
                                // §53
                                {
                                    'l_done_f: {
                                        a = 0i32;
                                        k = 1i32;
                                        while true {
                                            {
                                                if (((*self
                                                    .xord
                                                    .at::<256>(crate::ix::U((n) as usize)))
                                                    < 48i32)
                                                    || ((*self
                                                        .xord
                                                        .at::<256>(crate::ix::U((n) as usize)))
                                                        > 57i32))
                                                {
                                                    {
                                                        {
                                                            crate::system::wr_str(&mut self.term_out, "! TEX.POOL check sum doesn't have nine digits.");
                                                            crate::system::wr_ln(
                                                                &mut self.term_out,
                                                            );
                                                        }
                                                        {
                                                            let mut __f0 = ::core::mem::take(
                                                                &mut self.pool_file,
                                                            );
                                                            let __r = self.a_close(&mut __f0);
                                                            self.pool_file = __f0;
                                                            __r
                                                        };
                                                        get_strings_started = false;
                                                        break 'l_exit_f;
                                                    }
                                                }
                                                a = (((10i32).wrapping_mul(a)).wrapping_add(
                                                    (*self
                                                        .xord
                                                        .at::<256>(crate::ix::U((n) as usize))),
                                                ))
                                                .wrapping_sub(48i32);
                                                if (k == 9i32) {
                                                    break 'l_done_f;
                                                }
                                                k = (k).wrapping_add(1i32);
                                                n = crate::system::read_char(&mut self.pool_file);
                                            }
                                        }
                                    }
                                    if (a != 312141437i32) {
                                        {
                                            {
                                                crate::system::wr_str(
                                                    &mut self.term_out,
                                                    "! TEX.POOL doesn't match; TANGLE me again.",
                                                );
                                                crate::system::wr_ln(&mut self.term_out);
                                            }
                                            {
                                                let mut __f0 =
                                                    ::core::mem::take(&mut self.pool_file);
                                                let __r = self.a_close(&mut __f0);
                                                self.pool_file = __f0;
                                                __r
                                            };
                                            get_strings_started = false;
                                            break 'l_exit_f;
                                        }
                                    }
                                    c = true;
                                }
                            } else {
                                // §52
                                {
                                    if (((((*self.xord.at::<256>(crate::ix::U((m) as usize)))
                                        < 48i32)
                                        || ((*self.xord.at::<256>(crate::ix::U((m) as usize)))
                                            > 57i32))
                                        || ((*self.xord.at::<256>(crate::ix::U((n) as usize)))
                                            < 48i32))
                                        || ((*self.xord.at::<256>(crate::ix::U((n) as usize)))
                                            > 57i32))
                                    {
                                        {
                                            {
                                                crate::system::wr_str(&mut self.term_out, "! TEX.POOL line doesn't begin with two digits.");
                                                crate::system::wr_ln(&mut self.term_out);
                                            }
                                            {
                                                let mut __f0 =
                                                    ::core::mem::take(&mut self.pool_file);
                                                let __r = self.a_close(&mut __f0);
                                                self.pool_file = __f0;
                                                __r
                                            };
                                            get_strings_started = false;
                                            break 'l_exit_f;
                                        }
                                    }
                                    l = (((*self.xord.at::<256>(crate::ix::U((m) as usize)))
                                        .wrapping_mul(10i32))
                                    .wrapping_add(
                                        (*self.xord.at::<256>(crate::ix::U((n) as usize))),
                                    ))
                                    .wrapping_sub((48i32).wrapping_mul(11i32));
                                    if (((self.pool_ptr).wrapping_add(l))
                                        .wrapping_add(string_vacancies)
                                        > pool_size)
                                    {
                                        {
                                            {
                                                crate::system::wr_str(
                                                    &mut self.term_out,
                                                    "! You have to increase POOLSIZE.",
                                                );
                                                crate::system::wr_ln(&mut self.term_out);
                                            }
                                            {
                                                let mut __f0 =
                                                    ::core::mem::take(&mut self.pool_file);
                                                let __r = self.a_close(&mut __f0);
                                                self.pool_file = __f0;
                                                __r
                                            };
                                            get_strings_started = false;
                                            break 'l_exit_f;
                                        }
                                    }
                                    {
                                        let __for_end_9 = l;
                                        k = 1i32;
                                        while k <= __for_end_9 {
                                            {
                                                if crate::system::eoln(&self.pool_file) {
                                                    m = b' ';
                                                } else {
                                                    m = crate::system::read_char(
                                                        &mut self.pool_file,
                                                    );
                                                }
                                                {
                                                    {
                                                        let __ix38 = self.pool_ptr;
                                                        let __v39 = (*self
                                                            .xord
                                                            .at::<256>(crate::ix::U((m) as usize)));
                                                        self.str_pool
                                                            [crate::ix::U((__ix38) as usize)] =
                                                            __v39;
                                                    }
                                                    self.pool_ptr =
                                                        (self.pool_ptr).wrapping_add(1i32);
                                                }
                                            }
                                            k = k.wrapping_add(1);
                                        }
                                    }
                                    crate::system::read_ln(&mut self.pool_file);
                                    g = self.make_string();
                                }
                            }
                        }
                        if c {
                            break;
                        }
                    }
                    // §51
                    {
                        let mut __f0 = ::core::mem::take(&mut self.pool_file);
                        let __r = self.a_close(&mut __f0);
                        self.pool_file = __f0;
                        __r
                    };
                    get_strings_started = true;
                }
            } else {
                {
                    {
                        crate::system::wr_str(&mut self.term_out, "! I can't read TEX.POOL.");
                        crate::system::wr_ln(&mut self.term_out);
                    }
                    {
                        let mut __f0 = ::core::mem::take(&mut self.pool_file);
                        let __r = self.a_close(&mut __f0);
                        self.pool_file = __f0;
                        __r
                    };
                    get_strings_started = false;
                    break 'l_exit_f;
                }
            }
        }
        // §47
        get_strings_started
    }

    /// Here is a trivial procedure to print two digits; it is usually called with
    /// a parameter in the range `0<=n<=99`.
    // §66
    pub fn print_two(&mut self, mut n: i32) {
        n = (((((n) as i64).abs()) % ((100i32) as i64)) as i32);
        self.print_char((48i32).wrapping_add((n / 10i32)));
        self.print_char((48i32).wrapping_add((n % 10i32)));
    }

    /// Hexadecimal printing of nonnegative integers is accomplished by `print_hex`.
    // §67
    pub fn print_hex(&mut self, mut n: i32) {
        let mut k: i32 = 0; // §67
        k = 0i32;
        self.print_char(34i32);
        loop {
            self.dig[crate::ix::U((k) as usize)] = (n % 16i32);
            n = (n / 16i32);
            k = (k).wrapping_add(1i32);
            if (n == 0i32) {
                break;
            }
        }
        self.print_the_digs(k);
    }

    /// Roman numerals are produced by the `print_roman_int` routine.  Readers
    /// who like puzzles might enjoy trying to figure out how this tricky code
    /// works; therefore no explanation will be given. Notice that 1990 yields
    /// \.{mcmxc}, not \.{mxm}.
    // §69
    pub fn print_roman_int(&mut self, mut n: i32) {
        let mut j: pool_pointer = 0; // §69
        let mut k: pool_pointer = 0; // §69
        let mut u: nonnegative_integer = 0; // §69
        let mut v: nonnegative_integer = 0; // §69
        'l_exit_f: {
            j = (*self.str_start.at::<500001>(crate::ix::U((262i32) as usize)));
            v = 1000i32;
            while true {
                {
                    while (n >= v) {
                        {
                            self.print_char(
                                (*self.str_pool.at::<6250001>(crate::ix::U((j) as usize))),
                            );
                            n = (n).wrapping_sub(v);
                        }
                    }
                    if (n <= 0i32) {
                        break 'l_exit_f;
                    }
                    k = (j).wrapping_add(2i32);
                    u = (v).total_div(
                        (*self
                            .str_pool
                            .at::<6250001>(crate::ix::U(((k).wrapping_sub(1i32)) as usize)))
                        .wrapping_sub(48i32),
                    );
                    if ((*self
                        .str_pool
                        .at::<6250001>(crate::ix::U(((k).wrapping_sub(1i32)) as usize)))
                        == 50i32)
                    {
                        {
                            k = (k).wrapping_add(2i32);
                            u = (u).total_div(
                                (*self.str_pool.at::<6250001>(crate::ix::U(
                                    ((k).wrapping_sub(1i32)) as usize,
                                )))
                                .wrapping_sub(48i32),
                            );
                        }
                    }
                    if ((n).wrapping_add(u) >= v) {
                        {
                            self.print_char(
                                (*self.str_pool.at::<6250001>(crate::ix::U((k) as usize))),
                            );
                            n = (n).wrapping_add(u);
                        }
                    } else {
                        {
                            j = (j).wrapping_add(2i32);
                            v = (v).total_div(
                                (*self.str_pool.at::<6250001>(crate::ix::U(
                                    ((j).wrapping_sub(1i32)) as usize,
                                )))
                                .wrapping_sub(48i32),
                            );
                        }
                    }
                }
            }
        }
    }

    /// The `print` subroutine will not print a string that is still being
    /// created. The following procedure will.
    // §70
    pub fn print_current_string(&mut self) {
        let mut j: pool_pointer = 0; // §70
        j = (*self
            .str_start
            .at::<500001>(crate::ix::U((self.str_ptr) as usize)));
        while (j < self.pool_ptr) {
            {
                self.print_char((*self.str_pool.at::<6250001>(crate::ix::U((j) as usize))));
                j = (j).wrapping_add(1i32);
            }
        }
    }

    /// Here is a procedure that asks the user to type a line of input,
    /// assuming that the `selector` setting is either `term_only` or `term_and_log`.
    /// The input is placed into locations `first` through `last-1` of the
    /// `buffer` array, and echoed on the transcript file if appropriate.
    /// This procedure is never called when `interaction<scroll_mode`.
    // §71
    pub fn term_input(&mut self) {
        let mut k: i32 = 0; // §71
        self.flashtex_level_opened();
        crate::system::break_out(&mut self.term_out);
        if (!{
            let mut __f0 = ::core::mem::take(&mut self.term_in);
            let __r = self.input_ln(&mut __f0, true);
            self.term_in = __f0;
            __r
        }) {
            {
                self.cur_input.limit_field = 0i32;
                self.fatal_error(263i32);
            }
        }
        self.term_offset = 0i32;
        self.selector = (self.selector).wrapping_sub(1i32);
        k = self.first;
        while (k < self.last) {
            {
                {
                    let mut __f0 = ::core::mem::take(&mut k);
                    let __r = self.print_buffer(&mut __f0);
                    k = __f0;
                    __r
                };
            }
        }
        self.print_ln();
        self.selector = (self.selector).wrapping_add(1i32);
    }

    /// A dozen or so error messages end with a parenthesized integer, so we
    /// save a teeny bit of program space by declaring the following procedure:
    // §91
    pub fn int_error(&mut self, mut n: i32) {
        self.print(286i32);
        self.print_int(((n) as i64));
        self.print_char(41i32);
        self.error();
    }

    /// In anomalous cases, the print selector might be in an unknown state;
    /// the following subroutine is called to fix things just enough to keep
    /// running a bit longer.
    // §92
    pub fn normalize_selector(&mut self) {
        if self.log_opened {
            self.selector = term_and_log;
        } else {
            self.selector = term_only;
        }
        if (self.job_name == 0i32) {
            self.open_log_file();
        }
        if (self.interaction == batch_mode) {
            self.selector = (self.selector).wrapping_sub(1i32);
        }
    }

    /// When an interrupt has been detected, the program goes into its
    /// highest interaction level and lets the user have nearly the full flexibility of
    /// the `error` routine.  \TeX\ checks for interrupts only at times when it is
    /// safe to do this.
    // §98
    pub fn pause_for_instructions(&mut self) {
        if self.OK_to_interrupt {
            {
                self.interaction = error_stop_mode;
                if ((self.selector == log_only) || (self.selector == no_print)) {
                    self.selector = (self.selector).wrapping_add(1i32);
                }
                {
                    self.dg_mark();
                    if (self.interaction == error_stop_mode) {}
                    if self.file_line_error_style_p {
                        self.print_file_line();
                    } else {
                        self.print_nl(264i32);
                    }
                    self.print(296i32);
                }
                {
                    self.help_ptr = 3i32;
                    self.help_line[crate::ix::U((2i32) as usize)] = 297i32;
                    self.help_line[crate::ix::U((1i32) as usize)] = 298i32;
                    self.help_line[crate::ix::U((0i32) as usize)] = 299i32;
                }
                self.deletions_allowed = false;
                self.error();
                self.deletions_allowed = true;
                self.interrupt = 0i32;
            }
        }
    }

    /// Here is a routine that calculates half of an integer, using an
    /// unambiguous convention with respect to signed odd numbers.
    // §100
    pub fn half(&mut self, mut x: i32) -> i32 {
        let mut half: i32 = 0;
        if (((x) % 2) != 0) {
            half = ((x).wrapping_add(1i32) / 2i32);
        } else {
            half = (x / 2i32);
        }
        half
    }

    /// The following function is used to create a scaled integer from a given decimal
    /// fraction $(.d_0d_1\ldots d_{k-1})$, where `0<=k<=17`. The digit $d_i$ is
    /// given in `dig[i]`, and the calculation produces a correctly rounded result.
    // §102
    pub fn round_decimals(&mut self, mut k: small_number) -> scaled {
        let mut round_decimals: scaled = 0;
        let mut a: i32 = 0; // §102
        a = 0i32;
        while (k > 0i32) {
            {
                k = (k).wrapping_sub(1i32);
                a = ((a).wrapping_add(
                    (*self.dig.at::<23>(crate::ix::U((k) as usize))).wrapping_mul(two),
                ) / 10i32);
            }
        }
        round_decimals = ((a).wrapping_add(1i32) / 2i32);
        round_decimals
    }

    /// Conversely, here is a procedure analogous to `print_int`. If the output
    /// of this procedure is subsequently read by \TeX\ and converted by the
    /// `round_decimals` routine above, it turns out that the original value will
    /// be reproduced exactly; the ``simplest'' such decimal number is output,
    /// but there is always at least one digit following the decimal point.
    /// The invariant relation in the \&{repeat} loop is that a sequence of
    /// decimal digits yet to be printed will yield the original number if and only if
    /// they form a fraction~$f$ in the range $s-\delta\L10\cdot2^{16}f<s$.
    /// We can stop if and only if $f=0$ satisfies this condition; the loop will
    /// terminate before $s$ can possibly become zero.
    // §103
    pub fn print_scaled(&mut self, mut s: scaled) {
        let mut delta: scaled = 0; // §103
        if (s < 0i32) {
            {
                self.print_char(45i32);
                s = (s).wrapping_neg();
            }
        }
        if (s < 0i32) {
            {
                self.print_int(((32768i32) as i64));
                s = 0i32;
            }
        } else {
            {
                self.print_int(((s / unity) as i64));
                s = (s % unity);
            }
        }
        self.print_char(46i32);
        s = ((10i32).wrapping_mul(s)).wrapping_add(5i32);
        delta = 10i32;
        loop {
            if (delta > unity) {
                s = (s).wrapping_sub(17232i32);
            }
            self.print_char((48i32).wrapping_add((s / unity)));
            s = (10i32).wrapping_mul((s % unity));
            delta = (delta).wrapping_mul(10i32);
            if (s <= delta) {
                break;
            }
        }
    }

    /// The first arithmetical subroutine we need computes $nx+y$, where `x`
    /// and~`y` are `scaled` and `n` is an integer. We will also use it to
    /// multiply integers.
    // §105
    pub fn mult_and_add(
        &mut self,
        mut n: i32,
        mut x: scaled,
        mut y: scaled,
        mut max_answer: scaled,
    ) -> scaled {
        let mut mult_and_add: scaled = 0;
        if (n < 0i32) {
            {
                x = (x).wrapping_neg();
                n = (n).wrapping_neg();
            }
        }
        if (n == 0i32) {
            mult_and_add = y;
        } else {
            if ((x <= ((max_answer).wrapping_sub(y)).total_div(n))
                && ((x).wrapping_neg() <= ((max_answer).wrapping_add(y)).total_div(n)))
            {
                mult_and_add = ((n).wrapping_mul(x)).wrapping_add(y);
            } else {
                {
                    self.arith_error = true;
                    mult_and_add = 0i32;
                }
            }
        }
        mult_and_add
    }

    /// We also need to divide scaled dimensions by integers.
    // §106
    pub fn x_over_n(&mut self, mut x: scaled, mut n: i32) -> scaled {
        let mut x_over_n: scaled = 0;
        let mut negative: bool = false; // §106
        negative = false;
        if (n == 0i32) {
            {
                self.arith_error = true;
                x_over_n = 0i32;
                self.remainder = x;
            }
        } else {
            {
                if (n < 0i32) {
                    {
                        x = (x).wrapping_neg();
                        n = (n).wrapping_neg();
                        negative = true;
                    }
                }
                if (x >= 0i32) {
                    {
                        x_over_n = (x).total_div(n);
                        self.remainder = (x).total_mod(n);
                    }
                } else {
                    {
                        x_over_n = (((x).wrapping_neg()).total_div(n)).wrapping_neg();
                        self.remainder = (((x).wrapping_neg()).total_mod(n)).wrapping_neg();
                    }
                }
            }
        }
        if negative {
            self.remainder = (self.remainder).wrapping_neg();
        }
        x_over_n
    }

    /// Then comes the multiplication of a scaled number by a fraction `n/d`,
    /// where `n` and `d` are nonnegative integers `<=@t$2^{16}$@>` and `d` is
    /// positive. It would be too dangerous to multiply by~`n` and then divide
    /// by~`d`, in separate operations, since overflow might well occur; and it
    /// would be too inaccurate to divide by `d` and then multiply by `n`. Hence
    /// this subroutine simulates 1.5-precision arithmetic.
    // §107
    pub fn xn_over_d(&mut self, mut x: scaled, mut n: i32, mut d: i32) -> scaled {
        let mut xn_over_d: scaled = 0;
        let mut positive: bool = false; // §107
        let mut t: nonnegative_integer = 0; // §107
        let mut u: nonnegative_integer = 0; // §107
        let mut v: nonnegative_integer = 0; // §107
        if (x >= 0i32) {
            positive = true;
        } else {
            {
                x = (x).wrapping_neg();
                positive = false;
            }
        }
        t = (x % 32768i32).wrapping_mul(n);
        u = ((x / 32768i32).wrapping_mul(n)).wrapping_add((t / 32768i32));
        v = (((u).total_mod(d)).wrapping_mul(32768i32)).wrapping_add((t % 32768i32));
        if ((u).total_div(d) >= 32768i32) {
            self.arith_error = true;
        } else {
            u = ((32768i32).wrapping_mul((u).total_div(d))).wrapping_add((v).total_div(d));
        }
        if positive {
            {
                xn_over_d = u;
                self.remainder = (v).total_mod(d);
            }
        } else {
            {
                xn_over_d = (u).wrapping_neg();
                self.remainder = ((v).total_mod(d)).wrapping_neg();
            }
        }
        xn_over_d
    }

    /// The next subroutine is used to compute the ``badness'' of glue, when a
    /// total~`t` is supposed to be made from amounts that sum to~`s`.  According
    /// to {\sl The \TeX book}, the badness of this situation is $100(t/s)^3$;
    /// however, badness is simply a heuristic, so we need not squeeze out the
    /// last drop of accuracy when computing it. All we really want is an
    /// approximation that has similar properties.
    /// The actual method used to compute the badness is easier to read from the
    /// program than to describe in words. It produces an integer value that is a
    /// reasonably close approximation to $100(t/s)^3$, and all implementations
    /// of \TeX\ should use precisely this method. Any badness of $2^{13}$ or more is
    /// treated as infinitely bad, and represented by 10000.
    /// It is not difficult to prove that $$\hbox{`badness(t+1,s)>=badness(t,s)
    /// >=badness(t,s+1)`}.$$ The badness function defined here is capable of
    /// computing at most 1095 distinct values, but that is plenty.
    /// ...
    // §108
    pub fn badness(&mut self, mut t: scaled, mut s: scaled) -> halfword {
        let mut badness: halfword = 0;
        let mut r: i32 = 0; // §108
        if (t == 0i32) {
            badness = 0i32;
        } else {
            if (s <= 0i32) {
                badness = inf_bad;
            } else {
                {
                    if (t <= 7230584i32) {
                        r = ((t).wrapping_mul(297i32)).total_div(s);
                    } else {
                        if (s >= 1663497i32) {
                            r = (t).total_div((s / 297i32));
                        } else {
                            r = t;
                        }
                    }
                    if (r > 1290i32) {
                        badness = inf_bad;
                    } else {
                        badness = ((((r).wrapping_mul(r)).wrapping_mul(r)).wrapping_add(131072i32)
                            / 262144i32);
                    }
                }
            }
        }
        badness
    }

    /// The `make_frac` routine produces the `fraction` equivalent of
    /// `p/q`, given integers `p` and~`q`; it computes the integer
    /// $f=\lfloor2^{28}p/q+{1\over2}\rfloor$, when $p$ and $q$ are
    /// positive. If `p` and `q` are both of the same scaled type `t`,
    /// the ``type relation'' `make_frac(t,t)=fraction` is valid;
    /// and it's also possible to use the subroutine ``backwards,'' using
    /// the relation `make_frac(t,fraction)=t` between scaled types.
    /// If the result would have magnitude $2^{31}$ or more, `make_frac`
    /// sets `arith_error:=true`. Most of \MP's internal computations have
    /// been designed to avoid this sort of error.
    /// If this subroutine were programmed in assembly language on a typical
    /// machine, we could simply compute `(@t$2^{28}$@>*p)div q`, since a
    /// double-precision product can often be input to a fixed-point division
    /// instruction. But when we are restricted to \PASCAL\ arithmetic it
    /// ...
    // §112
    pub fn make_frac(&mut self, mut p: i32, mut q: i32) -> i32 {
        let mut make_frac: i32 = 0;
        let mut f: i32 = 0; // §112
        let mut n: i32 = 0; // §112
        let mut negative: bool = false; // §112
        let mut be_careful: i32 = 0; // §112
        if (p >= 0i32) {
            negative = false;
        } else {
            {
                p = (p).wrapping_neg();
                negative = true;
            }
        }
        if (q <= 0i32) {
            {
                q = (q).wrapping_neg();
                negative = (!negative);
            }
        }
        n = (p).total_div(q);
        p = (p).total_mod(q);
        if (n >= 8i32) {
            {
                self.arith_error = true;
                if negative {
                    make_frac = (2147483647i32).wrapping_neg();
                } else {
                    make_frac = el_gordo;
                }
            }
        } else {
            {
                n = ((n).wrapping_sub(1i32)).wrapping_mul(fraction_one);
                // §113
                f = 1i32;
                loop {
                    be_careful = (p).wrapping_sub(q);
                    p = (be_careful).wrapping_add(p);
                    if (p >= 0i32) {
                        f = ((f).wrapping_add(f)).wrapping_add(1i32);
                    } else {
                        {
                            f = (f).wrapping_add(f);
                            p = (p).wrapping_add(q);
                        }
                    }
                    if (f >= fraction_one) {
                        break;
                    }
                }
                be_careful = (p).wrapping_sub(q);
                if ((be_careful).wrapping_add(p) >= 0i32) {
                    f = (f).wrapping_add(1i32);
                }
                // §112
                if negative {
                    make_frac = ((f).wrapping_add(n)).wrapping_neg();
                } else {
                    make_frac = (f).wrapping_add(n);
                }
            }
        }
        make_frac
    }

    // §114
    pub fn take_frac(&mut self, mut q: i32, mut f: i32) -> i32 {
        let mut take_frac: i32 = 0;
        let mut p: i32 = 0; // §114
        let mut negative: bool = false; // §114
        let mut n: i32 = 0; // §114
        let mut be_careful: i32 = 0; // §114
                                     // §115
        if (f >= 0i32) {
            negative = false;
        } else {
            {
                f = (f).wrapping_neg();
                negative = true;
            }
        }
        if (q < 0i32) {
            {
                q = (q).wrapping_neg();
                negative = (!negative);
            }
        }
        // §114
        if (f < fraction_one) {
            n = 0i32;
        } else {
            {
                n = (f / fraction_one);
                f = (f % fraction_one);
                if (q <= (el_gordo).total_div(n)) {
                    n = (n).wrapping_mul(q);
                } else {
                    {
                        self.arith_error = true;
                        n = el_gordo;
                    }
                }
            }
        }
        f = (f).wrapping_add(268435456i32);
        // §116
        p = fraction_half;
        if (q < fraction_four) {
            loop {
                if (((f) % 2) != 0) {
                    p = ((p).wrapping_add(q) / 2i32);
                } else {
                    p = (p / 2i32);
                }
                f = (f / 2i32);
                if (f == 1i32) {
                    break;
                }
            }
        } else {
            loop {
                if (((f) % 2) != 0) {
                    p = (p).wrapping_add(((q).wrapping_sub(p) / 2i32));
                } else {
                    p = (p / 2i32);
                }
                f = (f / 2i32);
                if (f == 1i32) {
                    break;
                }
            }
        }
        // §114
        be_careful = (n).wrapping_sub(2147483647i32);
        if ((be_careful).wrapping_add(p) > 0i32) {
            {
                self.arith_error = true;
                n = (el_gordo).wrapping_sub(p);
            }
        }
        if negative {
            take_frac = ((n).wrapping_add(p)).wrapping_neg();
        } else {
            take_frac = (n).wrapping_add(p);
        }
        take_frac
    }

    // §119
    pub fn m_log(&mut self, mut x: i32) -> i32 {
        let mut m_log: i32 = 0;
        let mut y: i32 = 0; // §119
        let mut z: i32 = 0; // §119
        let mut k: i32 = 0; // §119
        if (x <= 0i32) {
            // §121
            {
                {
                    self.dg_mark();
                    if (self.interaction == error_stop_mode) {}
                    if self.file_line_error_style_p {
                        self.print_file_line();
                    } else {
                        self.print_nl(264i32);
                    }
                    self.print(300i32);
                }
                self.print_scaled(x);
                self.print(301i32);
                {
                    self.help_ptr = 2i32;
                    self.help_line[crate::ix::U((1i32) as usize)] = 302i32;
                    self.help_line[crate::ix::U((0i32) as usize)] = 303i32;
                }
                self.error();
                m_log = 0i32;
            }
        } else {
            // §119
            {
                y = 1302456860i32;
                z = 6581195i32;
                while (x < fraction_four) {
                    {
                        x = (x).wrapping_add(x);
                        y = (y).wrapping_sub(93032639i32);
                        z = (z).wrapping_sub(48782i32);
                    }
                }
                y = (y).wrapping_add((z / unity));
                k = 2i32;
                while (x > 1073741828i32) {
                    // §120
                    {
                        z = (((x).wrapping_sub(1i32))
                            .total_div((*self.two_to_the.at::<31>(crate::ix::U((k) as usize)))))
                        .wrapping_add(1i32);
                        while (x < (fraction_four).wrapping_add(z)) {
                            {
                                z = ((z).wrapping_add(1i32) / 2i32);
                                k = (k).wrapping_add(1i32);
                            }
                        }
                        y = (y).wrapping_add(
                            (*self.spec_log.at::<28>(crate::ix::U(((k) - 1) as usize))),
                        );
                        x = (x).wrapping_sub(z);
                    }
                }
                // §119
                m_log = (y / 8i32);
            }
        }
        m_log
    }

    /// The following somewhat different subroutine tests rigorously if $ab$ is
    /// greater than, equal to, or less than~$cd$,
    /// given integers $(a,b,c,d)$. In most cases a quick decision is reached.
    /// The result is $+1$, 0, or~$-1$ in the three respective cases.
    // §122
    pub fn ab_vs_cd(&mut self, mut a: i32, mut b: i32, mut c: i32, mut d: i32) -> i32 {
        let mut ab_vs_cd: i32 = 0;
        let mut q: i32 = 0; // §122
        let mut r: i32 = 0; // §122
        'l_exit_f: {
            // §123
            if (a < 0i32) {
                {
                    a = (a).wrapping_neg();
                    b = (b).wrapping_neg();
                }
            }
            if (c < 0i32) {
                {
                    c = (c).wrapping_neg();
                    d = (d).wrapping_neg();
                }
            }
            if (d <= 0i32) {
                {
                    if (b >= 0i32) {
                        if (((a == 0i32) || (b == 0i32)) && ((c == 0i32) || (d == 0i32))) {
                            {
                                ab_vs_cd = 0i32;
                                break 'l_exit_f;
                            }
                        } else {
                            {
                                ab_vs_cd = 1i32;
                                break 'l_exit_f;
                            }
                        }
                    }
                    if (d == 0i32) {
                        if (a == 0i32) {
                            {
                                ab_vs_cd = 0i32;
                                break 'l_exit_f;
                            }
                        } else {
                            {
                                ab_vs_cd = (1i32).wrapping_neg();
                                break 'l_exit_f;
                            }
                        }
                    }
                    q = a;
                    a = c;
                    c = q;
                    q = (b).wrapping_neg();
                    b = (d).wrapping_neg();
                    d = q;
                }
            } else {
                if (b <= 0i32) {
                    {
                        if (b < 0i32) {
                            if (a > 0i32) {
                                {
                                    ab_vs_cd = (1i32).wrapping_neg();
                                    break 'l_exit_f;
                                }
                            }
                        }
                        if (c == 0i32) {
                            {
                                ab_vs_cd = 0i32;
                                break 'l_exit_f;
                            }
                        } else {
                            {
                                ab_vs_cd = (1i32).wrapping_neg();
                                break 'l_exit_f;
                            }
                        }
                    }
                }
            }
            // §122
            while true {
                {
                    q = (a).total_div(d);
                    r = (c).total_div(b);
                    if (q != r) {
                        if (q > r) {
                            {
                                ab_vs_cd = 1i32;
                                break 'l_exit_f;
                            }
                        } else {
                            {
                                ab_vs_cd = (1i32).wrapping_neg();
                                break 'l_exit_f;
                            }
                        }
                    }
                    q = (a).total_mod(d);
                    r = (c).total_mod(b);
                    if (r == 0i32) {
                        if (q == 0i32) {
                            {
                                ab_vs_cd = 0i32;
                                break 'l_exit_f;
                            }
                        } else {
                            {
                                ab_vs_cd = 1i32;
                                break 'l_exit_f;
                            }
                        }
                    }
                    if (q == 0i32) {
                        {
                            ab_vs_cd = (1i32).wrapping_neg();
                            break 'l_exit_f;
                        }
                    }
                    a = b;
                    b = q;
                    c = d;
                    d = r;
                }
            }
        }
        ab_vs_cd
    }

    /// To consume a random integer, the program below will say ``next_random`'
    /// and then it will fetch `randoms[j_random]`.
    // §124
    pub fn new_randoms(&mut self) {
        let mut k: i32 = 0; // §124
        let mut x: i32 = 0; // §124
        {
            let __for_end_2 = 23i32;
            k = 0i32;
            while k <= __for_end_2 {
                {
                    x = (*self.randoms.at::<55>(crate::ix::U((k) as usize))).wrapping_sub(
                        (*self
                            .randoms
                            .at::<55>(crate::ix::U(((k).wrapping_add(31i32)) as usize))),
                    );
                    if (x < 0i32) {
                        x = (x).wrapping_add(268435456i32);
                    }
                    self.randoms[crate::ix::U((k) as usize)] = x;
                }
                k = k.wrapping_add(1);
            }
        }
        {
            let __for_end_2 = 54i32;
            k = 24i32;
            while k <= __for_end_2 {
                {
                    x = (*self.randoms.at::<55>(crate::ix::U((k) as usize))).wrapping_sub(
                        (*self
                            .randoms
                            .at::<55>(crate::ix::U(((k).wrapping_sub(24i32)) as usize))),
                    );
                    if (x < 0i32) {
                        x = (x).wrapping_add(268435456i32);
                    }
                    self.randoms[crate::ix::U((k) as usize)] = x;
                }
                k = k.wrapping_add(1);
            }
        }
        self.j_random = 54i32;
    }

    /// To initialize the `randoms` table, we call the following routine.
    // §125
    pub fn init_randoms(&mut self, mut seed: i32) {
        let mut j: i32 = 0; // §125
        let mut jj: i32 = 0; // §125
        let mut k: i32 = 0; // §125
        let mut i: i32 = 0; // §125
        j = (seed).wrapping_abs();
        if (j < 0i32) {
            j = fraction_four;
        }
        while (j >= fraction_one) {
            j = (j / 2i32);
        }
        k = 1i32;
        {
            let __for_end_2 = 54i32;
            i = 0i32;
            while i <= __for_end_2 {
                {
                    jj = k;
                    k = (j).wrapping_sub(k);
                    j = jj;
                    if (k < 0i32) {
                        k = (k).wrapping_add(268435456i32);
                    }
                    self.randoms[crate::ix::U(((i).wrapping_mul(21i32) % 55i32) as usize)] = j;
                }
                i = i.wrapping_add(1);
            }
        }
        self.new_randoms();
        self.new_randoms();
        self.new_randoms();
    }

    /// To produce a uniform random number in the range `0<=u<x` or `0>=u>x`
    /// or `0=u=x`, given a `scaled` value~`x`, we proceed as shown here.
    /// Note that the call of `take_frac` will produce the values 0 and~`x`
    /// with about half the probability that it will produce any other particular
    /// values between 0 and~`x`, because it rounds its answers.
    // §126
    pub fn unif_rand(&mut self, mut x: i32) -> i32 {
        let mut unif_rand: i32 = 0;
        let mut y: i32 = 0; // §126
        if (self.j_random == 0i32) {
            self.new_randoms();
        } else {
            self.j_random = (self.j_random).wrapping_sub(1i32);
        }
        y = self.take_frac(
            (x).wrapping_abs(),
            (*self
                .randoms
                .at::<55>(crate::ix::U((self.j_random) as usize))),
        );
        if (y == (x).wrapping_abs()) {
            unif_rand = 0i32;
        } else {
            if (x > 0i32) {
                unif_rand = y;
            } else {
                unif_rand = (y).wrapping_neg();
            }
        }
        unif_rand
    }

    /// Finally, a normal deviate with mean zero and unit standard deviation
    /// can readily be obtained with the ratio method (Algorithm 3.4.1R in
    /// {\sl The Art of Computer Programming\/}).
    // §127
    pub fn norm_rand(&mut self) -> i32 {
        let mut norm_rand: i32 = 0;
        let mut x: i32 = 0; // §127
        let mut u: i32 = 0; // §127
        let mut l: i32 = 0; // §127
        loop {
            loop {
                if (self.j_random == 0i32) {
                    self.new_randoms();
                } else {
                    self.j_random = (self.j_random).wrapping_sub(1i32);
                }
                x = self.take_frac(
                    112429i32,
                    (*self
                        .randoms
                        .at::<55>(crate::ix::U((self.j_random) as usize)))
                    .wrapping_sub(134217728i32),
                );
                if (self.j_random == 0i32) {
                    self.new_randoms();
                } else {
                    self.j_random = (self.j_random).wrapping_sub(1i32);
                }
                u = (*self
                    .randoms
                    .at::<55>(crate::ix::U((self.j_random) as usize)));
                if ((((x) as i64).abs()) < ((u) as i64)) {
                    break;
                }
            }
            x = self.make_frac(x, u);
            l = (139548960i32).wrapping_sub(self.m_log(u));
            if (self.ab_vs_cd(1024i32, l, x, x) >= 0i32) {
                break;
            }
        }
        norm_rand = x;
        norm_rand
    }

    /// The procedure `show_token_list`, which prints a symbolic form of
    /// the token list that starts at a given node `p`, illustrates these
    /// conventions. The token list being displayed should not begin with a reference
    /// count. However, the procedure is intended to be robust, so that if the
    /// memory links are awry or if `p` is not really a pointer to a token list,
    /// nothing catastrophic will happen.
    /// An additional parameter `q` is also given; this parameter is either null
    /// or it points to a node in the token list where a certain magic computation
    /// takes place that will be explained later. (Basically, `q` is non-null when
    /// we are printing the two-line context information at the time of an error
    /// message; `q` marks the place corresponding to where the second line
    /// should begin.)
    /// For example, if `p` points to the node containing the first \.a in the
    /// token list above, then `show_token_list` will print the string
    /// ...
    // §314
    pub fn show_token_list(&mut self, mut p: i32, mut q: i32, mut l: i32) {
        let mut m: i32 = 0; // §314
        let mut c: i32 = 0; // §314
        let mut match_chr: ASCII_code = 0; // §314
        let mut n: ASCII_code = 0; // §314
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            self.ls_show(p);
            match_chr = 35i32;
            n = 48i32;
            self.tally = 0i32;
            while ((p != null) && (self.tally < l)) {
                {
                    if (p == q) {
                        // §342
                        {
                            self.first_count = self.tally;
                            self.trick_count = (((self.tally).wrapping_add(1i32))
                                .wrapping_add(self.error_line))
                            .wrapping_sub(self.half_error_line);
                            if (self.trick_count < self.error_line) {
                                self.trick_count = self.error_line;
                            }
                        }
                    }
                    // §315
                    if ((p < self.hi_mem_min) || (p > self.mem_end)) {
                        {
                            self.print_esc(314i32);
                            break 'l_exit_f;
                        }
                    }
                    if (__av_mem[crate::ix::U((p) as usize)].hh_lh() >= cs_token_flag) {
                        self.print_cs(
                            (__av_mem[crate::ix::U((p) as usize)].hh_lh()).wrapping_sub(4095i32),
                        );
                    } else {
                        {
                            m = (__av_mem[crate::ix::U((p) as usize)].hh_lh() / 256i32);
                            c = (__av_mem[crate::ix::U((p) as usize)].hh_lh() % 256i32);
                            if (__av_mem[crate::ix::U((p) as usize)].hh_lh() < 0i32) {
                                self.print_esc(647i32);
                            } else {
                                // §316
                                match m {
                                    left_brace | right_brace | math_shift | tab_mark | sup_mark
                                    | sub_mark | spacer | letter | other_char => {
                                        self.print(c);
                                    }
                                    mac_param => {
                                        self.print(c);
                                        self.print(c);
                                    }
                                    out_param => {
                                        self.print(match_chr);
                                        if (c <= 9i32) {
                                            self.print_char((c).wrapping_add(48i32));
                                        } else {
                                            {
                                                self.print_char(33i32);
                                                break 'l_exit_f;
                                            }
                                        }
                                    }
                                    match_ => {
                                        match_chr = c;
                                        self.print(c);
                                        n = (n).wrapping_add(1i32);
                                        self.print_char(n);
                                        if (n > 57i32) {
                                            break 'l_exit_f;
                                        }
                                    }
                                    end_match => {
                                        if (c == 0i32) {
                                            self.print(648i32);
                                        }
                                    }
                                    _ => {
                                        self.print_esc(647i32);
                                    }
                                }
                            }
                        }
                    }
                    // §314
                    p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                }
            }
            if (p != null) {
                self.print_esc(429i32);
            }
        }
    }

    /// Here is a procedure that uses `scanner_status` to print a warning message
    /// when a subfile has ended, and at certain other crucial times:
    /// @<Declare the procedure called `runaway`
    // §328
    pub fn runaway(&mut self) {
        let mut p: halfword = 0; // §328
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if (self.scanner_status > skipping) {
            {
                match self.scanner_status {
                    defining => {
                        self.print_nl(662i32);
                        p = self.def_ref;
                    }
                    matching => {
                        self.print_nl(663i32);
                        p = temp_head;
                    }
                    aligning => {
                        self.print_nl(664i32);
                        p = hold_head;
                    }
                    absorbing => {
                        self.print_nl(665i32);
                        p = self.def_ref;
                    }
                    _ => {}
                }
                self.print_char(63i32);
                self.print_ln();
                self.show_token_list(
                    __av_mem[crate::ix::U((p) as usize)].hh_rh(),
                    null,
                    (self.error_line).wrapping_sub(10i32),
                );
            }
        }
    }

    /// The function `get_avail` returns a pointer to a new one-word node whose
    /// `link` field is null. However, \TeX\ will halt if there is no more room left.
    /// If the available-space list is empty, i.e., if `avail=null`,
    /// we try first to increase `mem_end`. If that cannot be done, i.e., if
    /// `mem_end=mem_max`, we try to decrease `hi_mem_min`. If that cannot be
    /// done, i.e., if `hi_mem_min=lo_mem_max+1`, we have to quit.
    // §138
    #[inline(always)]
    pub fn get_avail(&mut self) -> halfword {
        let mut get_avail: halfword = 0;
        let mut p: halfword = 0; // §138
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        p = self.avail;
        if (p == null) {
            if (self.seg_ptr > 0i32) {
                {
                    self.seg_ptr = (self.seg_ptr).wrapping_sub(1i32);
                    p = (*self
                        .seg_stack
                        .at::<16384>(crate::ix::U((self.seg_ptr) as usize)));
                    self.seg_stack[crate::ix::U((self.seg_ptr) as usize)] = null;
                }
            }
        }
        if (p != null) {
            self.avail = __av_mem[crate::ix::U((p) as usize)].hh_rh();
        } else {
            if (self.mem_end < mem_max) {
                {
                    self.mem_end = (self.mem_end).wrapping_add(1i32);
                    p = self.mem_end;
                }
            } else {
                {
                    self.hi_mem_min = (self.hi_mem_min).wrapping_sub(1i32);
                    p = self.hi_mem_min;
                    if (self.hi_mem_min <= self.lo_mem_max) {
                        {
                            self.runaway();
                            self.overflow(
                                304i32,
                                ((mem_max).wrapping_add(1i32)).wrapping_sub(mem_min),
                            );
                        }
                    }
                }
            }
        }
        __av_mem[crate::ix::U((p) as usize)].set_hh_rh(null);
        self.dl_new_node(p);
        get_avail = p;
        get_avail
    }

    /// The procedure `flush_list(p)` frees an entire linked list of
    /// one-word nodes that starts at position `p`.
    // §141
    #[inline(always)]
    pub fn flush_list(&mut self, mut p: halfword) {
        let mut q: halfword = 0; // §141
        let mut r: halfword = 0; // §141
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if (p != null) {
            if (__av_mem[crate::ix::U((p) as usize)].hh_rh() == null) {
                {
                    {
                        let __v40 = self.avail;
                        __av_mem[crate::ix::U((p) as usize)].set_hh_rh(__v40);
                    }
                    self.avail = p;
                }
            } else {
                if (self.seg_ptr < seg_size) {
                    {
                        if (self.avail != null) {
                            {
                                {
                                    let __ix41 = self.seg_ptr;
                                    let __v42 = self.avail;
                                    self.seg_stack[crate::ix::U((__ix41) as usize)] = __v42;
                                }
                                self.seg_ptr = (self.seg_ptr).wrapping_add(1i32);
                            }
                        }
                        self.avail = p;
                    }
                } else {
                    {
                        r = p;
                        loop {
                            q = r;
                            r = __av_mem[crate::ix::U((r) as usize)].hh_rh();
                            if (r == null) {
                                break;
                            }
                        }
                        {
                            let __v43 = self.avail;
                            __av_mem[crate::ix::U((q) as usize)].set_hh_rh(__v43);
                        }
                        self.avail = p;
                    }
                }
            }
        }
    }

    /// A call to `get_node` with argument `s` returns a pointer to a new node
    /// of size~`s`, which must be 2~or more. The `link` field of the first word
    /// of this new node is set to null. An overflow stop occurs if no suitable
    /// space exists.
    /// If `get_node` is called with $s=2^{30}$, it simply merges adjacent free
    /// areas and returns the value `max_halfword`.
    // §143
    pub fn get_node(&mut self, mut s: i32) -> halfword {
        let mut get_node: halfword = 0;
        let mut p: halfword = 0; // §143
        let mut q: halfword = 0; // §143
        let mut r: i32 = 0; // §143
        let mut t: i32 = 0; // §143
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        // goto labels: restart, found, exit
        let mut __goto_1: i32 = 0;
        'l_dispatch_1: loop {
            if __goto_1 <= 0 {
                p = self.rover;
                loop {
                    // §145
                    q = (p).wrapping_add(__av_mem[crate::ix::U((p) as usize)].hh_lh());
                    while (__av_mem[crate::ix::U((q) as usize)].hh_rh() == empty_flag) {
                        {
                            t = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_rh();
                            if (q == self.rover) {
                                self.rover = t;
                            }
                            {
                                let __v44 = __av_mem
                                    [crate::ix::U(((q).wrapping_add(1i32)) as usize)]
                                .hh_lh();
                                __av_mem[crate::ix::U(((t).wrapping_add(1i32)) as usize)]
                                    .set_hh_lh(__v44);
                            }
                            {
                                let __ix45 = (__av_mem
                                    [crate::ix::U(((q).wrapping_add(1i32)) as usize)]
                                .hh_lh())
                                .wrapping_add(1i32);
                                __av_mem[crate::ix::U((__ix45) as usize)].set_hh_rh(t);
                            }
                            q = (q).wrapping_add(__av_mem[crate::ix::U((q) as usize)].hh_lh());
                        }
                    }
                    r = (q).wrapping_sub(s);
                    if (r > (p).wrapping_add(1i32)) {
                        // §146
                        {
                            __av_mem[crate::ix::U((p) as usize)].set_hh_lh((r).wrapping_sub(p));
                            self.rover = p;
                            {
                                __goto_1 = 1;
                                continue 'l_dispatch_1;
                            }
                        }
                    }
                    // §145
                    if (r == p) {
                        if (__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh() != p)
                        {
                            // §147
                            {
                                self.rover = __av_mem
                                    [crate::ix::U(((p).wrapping_add(1i32)) as usize)]
                                .hh_rh();
                                t = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)]
                                    .hh_lh();
                                {
                                    let __ix46 = (self.rover).wrapping_add(1i32);
                                    __av_mem[crate::ix::U((__ix46) as usize)].set_hh_lh(t);
                                }
                                {
                                    let __v47 = self.rover;
                                    __av_mem[crate::ix::U(((t).wrapping_add(1i32)) as usize)]
                                        .set_hh_rh(__v47);
                                }
                                {
                                    __goto_1 = 1;
                                    continue 'l_dispatch_1;
                                }
                            }
                        }
                    }
                    // §145
                    __av_mem[crate::ix::U((p) as usize)].set_hh_lh((q).wrapping_sub(p));
                    // §143
                    p = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh();
                    if (p == self.rover) {
                        break;
                    }
                }
                if (s == 1073741824i32) {
                    {
                        get_node = max_halfword;
                        {
                            __goto_1 = 2;
                            continue 'l_dispatch_1;
                        }
                    }
                }
                if ((self.lo_mem_max).wrapping_add(2i32) < self.hi_mem_min) {
                    if ((self.lo_mem_max).wrapping_add(2i32) <= 268435455i32) {
                        // §144
                        {
                            if ((self.hi_mem_min).wrapping_sub(self.lo_mem_max) >= 1998i32) {
                                t = (self.lo_mem_max).wrapping_add(1000i32);
                            } else {
                                t = ((self.lo_mem_max).wrapping_add(1i32)).wrapping_add(
                                    ((self.hi_mem_min).wrapping_sub(self.lo_mem_max) / 2i32),
                                );
                            }
                            p = __av_mem[crate::ix::U(((self.rover).wrapping_add(1i32)) as usize)]
                                .hh_lh();
                            q = self.lo_mem_max;
                            __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_hh_rh(q);
                            {
                                let __ix48 = (self.rover).wrapping_add(1i32);
                                __av_mem[crate::ix::U((__ix48) as usize)].set_hh_lh(q);
                            }
                            if (t > 268435455i32) {
                                t = 268435455i32;
                            }
                            {
                                let __v49 = self.rover;
                                __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)]
                                    .set_hh_rh(__v49);
                            }
                            __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_lh(p);
                            __av_mem[crate::ix::U((q) as usize)].set_hh_rh(empty_flag);
                            {
                                let __v50 = (t).wrapping_sub(self.lo_mem_max);
                                __av_mem[crate::ix::U((q) as usize)].set_hh_lh(__v50);
                            }
                            self.lo_mem_max = t;
                            {
                                let __ix51 = self.lo_mem_max;
                                __av_mem[crate::ix::U((__ix51) as usize)].set_hh_rh(null);
                            }
                            {
                                let __ix52 = self.lo_mem_max;
                                __av_mem[crate::ix::U((__ix52) as usize)].set_hh_lh(null);
                            }
                            self.rover = q;
                            {
                                __goto_1 = 0;
                                continue 'l_dispatch_1;
                            }
                        }
                    }
                }
                // §143
                self.overflow(304i32, ((mem_max).wrapping_add(1i32)).wrapping_sub(mem_min));
            }
            if __goto_1 <= 1 {
                // found
                __av_mem[crate::ix::U((r) as usize)].set_hh_rh(null);
                self.dl_new_node(r);
                self.var_used = (self.var_used).wrapping_add(s);
                // §1913
                if (s >= medium_node_size) {
                    {
                        {
                            let __v53 = self.cur_input.synctex_node_tag_field;
                            __av_mem
                                [crate::ix::U((((r).wrapping_add(s)).wrapping_sub(2i32)) as usize)]
                            .set_int(__v53);
                        }
                        {
                            let __v54 = self.line;
                            __av_mem
                                [crate::ix::U((((r).wrapping_add(s)).wrapping_sub(1i32)) as usize)]
                            .set_int(__v54);
                        }
                    }
                }
                // §143
                get_node = r;
            }
            if __goto_1 <= 2 { // exit
            }
            break 'l_dispatch_1;
        }
        get_node
    }

    /// Conversely, when some variable-size node `p` of size `s` is no longer needed,
    /// the operation `free_node(p,s)` will make its words available, by inserting
    /// `p` as a new empty node just before where `rover` now points.
    // §148
    pub fn free_node(&mut self, mut p: halfword, mut s: halfword) {
        let mut q: halfword = 0; // §148
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if (s == box_node_size) {
            if self.bm_rec_on {
                self.flashtex_bm_free_box(p);
            }
        }
        __av_mem[crate::ix::U((p) as usize)].set_hh_lh(s);
        __av_mem[crate::ix::U((p) as usize)].set_hh_rh(empty_flag);
        q = __av_mem[crate::ix::U(((self.rover).wrapping_add(1i32)) as usize)].hh_lh();
        __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_hh_lh(q);
        {
            let __v55 = self.rover;
            __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_hh_rh(__v55);
        }
        {
            let __ix56 = (self.rover).wrapping_add(1i32);
            __av_mem[crate::ix::U((__ix56) as usize)].set_hh_lh(p);
        }
        __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_rh(p);
        self.var_used = (self.var_used).wrapping_sub(s);
    }

    /// Just before \.{INITEX} writes out the memory, it sorts the doubly linked
    /// available space list. The list is probably very short at such times, so a
    /// simple insertion sort is used. The smallest available location will be
    /// pointed to by `rover`, the next-smallest by `rlink(rover)`, etc.
    // §149
    pub fn sort_avail(&mut self) {
        let mut p: halfword = 0; // §149
        let mut q: halfword = 0; // §149
        let mut r: halfword = 0; // §149
        let mut old_rover: halfword = 0; // §149
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        p = self.get_node(1073741824i32);
        p = __av_mem[crate::ix::U(((self.rover).wrapping_add(1i32)) as usize)].hh_rh();
        {
            let __ix57 = (self.rover).wrapping_add(1i32);
            __av_mem[crate::ix::U((__ix57) as usize)].set_hh_rh(max_halfword);
        }
        old_rover = self.rover;
        while (p != old_rover) {
            // §150
            if (p < self.rover) {
                {
                    q = p;
                    p = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_rh();
                    {
                        let __v58 = self.rover;
                        __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_rh(__v58);
                    }
                    self.rover = q;
                }
            } else {
                {
                    q = self.rover;
                    while (__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_rh() < p) {
                        q = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_rh();
                    }
                    r = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh();
                    {
                        let __v59 =
                            __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_rh();
                        __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_hh_rh(__v59);
                    }
                    __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_rh(p);
                    p = r;
                }
            }
        }
        // §149
        p = self.rover;
        while (__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh() != max_halfword) {
            {
                {
                    let __ix60 = (__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)]
                        .hh_rh())
                    .wrapping_add(1i32);
                    __av_mem[crate::ix::U((__ix60) as usize)].set_hh_lh(p);
                }
                p = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh();
            }
        }
        {
            let __v61 = self.rover;
            __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_hh_rh(__v61);
        }
        {
            let __ix62 = (self.rover).wrapping_add(1i32);
            __av_mem[crate::ix::U((__ix62) as usize)].set_hh_lh(p);
        }
    }

    /// The `new_null_box` function returns a pointer to an `hlist_node` in
    /// which all subfields have the values corresponding to `\.{\\hbox\{\}}'.
    /// (The `subtype` field is set to `min_quarterword`, for historic reasons
    /// that are no longer relevant.)
    // §154
    pub fn new_null_box(&mut self) -> halfword {
        let mut new_null_box: halfword = 0;
        let mut p: halfword = 0; // §154
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        p = self.get_node(box_node_size);
        __av_mem[crate::ix::U((p) as usize)].set_hh_b0(hlist_node);
        __av_mem[crate::ix::U((p) as usize)].set_hh_b1(min_quarterword);
        __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_int(0i32);
        __av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].set_int(0i32);
        __av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].set_int(0i32);
        __av_mem[crate::ix::U(((p).wrapping_add(4i32)) as usize)].set_int(0i32);
        __av_mem[crate::ix::U(((p).wrapping_add(5i32)) as usize)].set_hh_rh(null);
        __av_mem[crate::ix::U(((p).wrapping_add(5i32)) as usize)].set_hh_b0(normal);
        __av_mem[crate::ix::U(((p).wrapping_add(5i32)) as usize)].set_hh_b1(normal);
        __av_mem[crate::ix::U(((p).wrapping_add(6i32)) as usize)].set_gr(0.0f64);
        new_null_box = p;
        new_null_box
    }

    /// A new rule node is delivered by the `new_rule` function. It
    /// makes all the dimensions ``running,'' so you have to change the
    /// ones that are not allowed to run.
    // §157
    pub fn new_rule(&mut self) -> halfword {
        let mut new_rule: halfword = 0;
        let mut p: halfword = 0; // §157
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        p = self.get_node(rule_node_size);
        __av_mem[crate::ix::U((p) as usize)].set_hh_b0(rule_node);
        __av_mem[crate::ix::U((p) as usize)].set_hh_b1(0i32);
        __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)]
            .set_int((1073741824i32).wrapping_neg());
        __av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)]
            .set_int((1073741824i32).wrapping_neg());
        __av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)]
            .set_int((1073741824i32).wrapping_neg());
        new_rule = p;
        new_rule
    }

    /// The `new_ligature` function creates a ligature node having given
    /// contents of the `font`, `character`, and `lig_ptr` fields. We also have
    /// a `new_lig_item` function, which returns a two-word node having a given
    /// `character` field. Such nodes are used for temporary processing as ligatures
    /// are being created.
    // §162
    pub fn new_ligature(
        &mut self,
        mut f: quarterword,
        mut c: quarterword,
        mut q: halfword,
    ) -> halfword {
        let mut new_ligature: halfword = 0;
        let mut p: halfword = 0; // §162
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        p = self.get_node(small_node_size);
        __av_mem[crate::ix::U((p) as usize)].set_hh_b0(ligature_node);
        __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_hh_b0(f);
        __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_hh_b1(c);
        __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_hh_rh(q);
        __av_mem[crate::ix::U((p) as usize)].set_hh_b1(0i32);
        new_ligature = p;
        new_ligature
    }
}
