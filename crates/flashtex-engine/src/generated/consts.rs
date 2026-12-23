// GENERATED FILE -- DO NOT EDIT.
// Constants from WEB's `@<Constants in the outer block@>`, and the WEB macros
// that TANGLE writes as numbers.
// Regenerate with the command in tools/web2rust/README.md.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]
#![allow(unused_parens, unused_mut, unused_variables, unused_assignments)]
#![allow(unused_imports, unused_labels, while_true)]
#![allow(dead_code, unreachable_code, unused_comparisons, clippy::all)]

// §11
pub const mem_max: i32 = 4999999i32;
// §11
pub const mem_min: i32 = 0i32;
// §11
pub const buf_size: i32 = 200000i32;
// §11
pub const stack_size: i32 = 10000i32;
// §11
pub const max_in_open: i32 = 15i32;
// §11
pub const font_max: i32 = 9000i32;
// §11
pub const font_mem_size: i32 = 8000000i32;
// §11
pub const param_size: i32 = 20000i32;
// §11
pub const nest_size: i32 = 1000i32;
// §11
pub const max_strings: i32 = 500000i32;
// §11
pub const string_vacancies: i32 = 90000i32;
// §11
pub const pool_size: i32 = 6250000i32;
// §11
pub const save_size: i32 = 200000i32;
// §11
pub const trie_size: i32 = 1100000i32;
// §11
pub const trie_op_size: i32 = 35111i32;
// §11
pub const dvi_buf_size: i32 = 16384i32;
// §11
pub const file_name_size: i32 = 1024i32;
// §11
pub const pool_name: &str = "TeXformats:TEX.POOL                     ";
// §676
pub const inf_pdf_mem_size: i32 = 10000i32;
// §676
pub const sup_pdf_mem_size: i32 = 10000000i32;
// §680
pub const pdf_op_buf_size: i32 = 16384i32;
// §680
pub const inf_pdf_os_buf_size: i32 = 1i32;
// §680
pub const sup_pdf_os_buf_size: i32 = 5000000i32;
// §680
pub const pdf_os_max_objs: i32 = 100i32;
// §696
pub const inf_obj_tab_size: i32 = 1000i32;
// §696
pub const sup_obj_tab_size: i32 = 8388607i32;
// §696
pub const inf_dest_names_size: i32 = 1000i32;
// §696
pub const sup_dest_names_size: i32 = 500000i32;
// §696
pub const inf_pk_dpi: i32 = 72i32;
// §696
pub const sup_pk_dpi: i32 = 8000i32;
// §696
pub const pdf_objtype_max: i32 = head_tab_max;
// §722
pub const vf_max_recursion: i32 = 10i32;
// §722
pub const vf_stack_size: i32 = 100i32;
// §1632
pub const pdf_max_link_level: i32 = 10i32;
// §1879
pub const layout_frozen_control_sequence: i32 = frozen_control_sequence;
// §1879
pub const layout_undefined_control_sequence: i32 = undefined_control_sequence;
// §1879
pub const layout_glue_base: i32 = glue_base;
// §1879
pub const layout_local_base: i32 = local_base;
// §1879
pub const layout_int_base: i32 = int_base;
// §1879
pub const layout_count_base: i32 = count_base;
// §1879
pub const layout_mag_loc: i32 = 29294i32;
// §1879
pub const layout_eqtb_size: i32 = eqtb_size;
// §1879
pub const layout_eqtb_top: i32 = eqtb_top;
// §1879
pub const layout_hash_prime: i32 = hash_prime;
// §1879
pub const layout_etex_int_base: i32 = etex_int_base;

// WEB macros whose expansion is an integer constant.
// §2
pub const eTeX_revision: i32 = 256i32;
// §2
pub const eTeX_version: i32 = 2i32;
// §2
pub const pdftex_revision: i32 = 257i32;
// §2
pub const pdftex_version: i32 = 140i32;
// §12
pub const font_base: i32 = 0i32;
// §12
pub const hash_prime: i32 = 8501i32;
// §12
pub const hash_size: i32 = 15000i32;
// §12
pub const hyph_size: i32 = 8191i32;
// §12
pub const mem_bot: i32 = 0i32;
// §12
pub const mem_top: i32 = 4999999i32;
// §16
pub const empty: i32 = 0i32;
// §19
pub const first_text_char: i32 = 0i32;
// §19
pub const last_text_char: i32 = 255i32;
// §22
pub const carriage_return: i32 = 13i32;
// §22
pub const invalid_code: i32 = 127i32;
// §22
pub const null_code: i32 = 0i32;
// §54
pub const log_only: i32 = 18i32;
// §54
pub const new_string: i32 = 21i32;
// §54
pub const no_print: i32 = 16i32;
// §54
pub const pseudo: i32 = 20i32;
// §54
pub const term_and_log: i32 = 19i32;
// §54
pub const term_only: i32 = 17i32;
// §73
pub const batch_mode: i32 = 0i32;
// §73
pub const error_stop_mode: i32 = 3i32;
// §73
pub const nonstop_mode: i32 = 1i32;
// §73
pub const scroll_mode: i32 = 2i32;
// §73
pub const unspecified_mode: i32 = 4i32;
// §76
pub const error_message_issued: i32 = 2i32;
// §76
pub const fatal_error_stop: i32 = 3i32;
// §76
pub const spotless: i32 = 0i32;
// §76
pub const warning_issued: i32 = 1i32;
// §101
pub const two: i32 = 131072i32;
// §101
pub const unity: i32 = 65536i32;
// §108
pub const inf_bad: i32 = 10000i32;
// §111
pub const el_gordo: i32 = 2147483647i32;
// §111
pub const fraction_four: i32 = 1073741824i32;
// §111
pub const fraction_half: i32 = 134217728i32;
// §111
pub const fraction_one: i32 = 268435456i32;
// §128
pub const max_halfword: i32 = 268435455i32;
// §128
pub const max_quarterword: i32 = 255i32;
// §128
pub const min_halfword: i32 = 0i32;
// §128
pub const min_quarterword: i32 = 0i32;
// §133
pub const null: i32 = 0i32;
// §142
pub const empty_flag: i32 = 268435455i32;
// §153
pub const box_node_size: i32 = 9i32;
// §153
pub const depth_offset: i32 = 2i32;
// §153
pub const height_offset: i32 = 3i32;
// §153
pub const hlist_node: i32 = 0i32;
// §153
pub const normal: i32 = 0i32;
// §153
pub const shrinking: i32 = 2i32;
// §153
pub const stretching: i32 = 1i32;
// §153
pub const width_offset: i32 = 1i32;
// §155
pub const vlist_node: i32 = 1i32;
// §156
pub const rule_node: i32 = 2i32;
// §156
pub const rule_node_size: i32 = 6i32;
// §158
pub const ins_node: i32 = 3i32;
// §158
pub const ins_node_size: i32 = 5i32;
// §159
pub const mark_node: i32 = 4i32;
// §159
pub const medium_node_size: i32 = 4i32;
// §159
pub const small_node_size: i32 = 2i32;
// §160
pub const adjust_node: i32 = 5i32;
// §161
pub const ligature_node: i32 = 6i32;
// §163
pub const disc_node: i32 = 7i32;
// §164
pub const whatsit_node: i32 = 8i32;
// §165
pub const L_code: i32 = 4i32;
// §165
pub const R_code: i32 = 8i32;
// §165
pub const after: i32 = 1i32;
// §165
pub const before: i32 = 0i32;
// §165
pub const begin_L_code: i32 = 6i32;
// §165
pub const begin_M_code: i32 = 2i32;
// §165
pub const begin_R_code: i32 = 10i32;
// §165
pub const end_L_code: i32 = 7i32;
// §165
pub const end_M_code: i32 = 3i32;
// §165
pub const end_R_code: i32 = 11i32;
// §165
pub const math_node: i32 = 9i32;
// §167
pub const a_leaders: i32 = 100i32;
// §167
pub const c_leaders: i32 = 101i32;
// §167
pub const cond_math_glue: i32 = 98i32;
// §167
pub const glue_node: i32 = 10i32;
// §167
pub const mu_glue: i32 = 99i32;
// §167
pub const x_leaders: i32 = 102i32;
// §168
pub const fil: i32 = 1i32;
// §168
pub const fill: i32 = 2i32;
// §168
pub const filll: i32 = 3i32;
// §168
pub const glue_spec_size: i32 = 4i32;
// §173
pub const acc_kern: i32 = 2i32;
// §173
pub const auto_kern: i32 = 3i32;
// §173
pub const ef_code_base: i32 = 4i32;
// §173
pub const explicit: i32 = 1i32;
// §173
pub const kern_node: i32 = 11i32;
// §173
pub const kn_ac_code_base: i32 = 11i32;
// §173
pub const kn_bc_code_base: i32 = 10i32;
// §173
pub const kn_bs_code_base: i32 = 7i32;
// §173
pub const left_side: i32 = 0i32;
// §173
pub const lp_code_base: i32 = 2i32;
// §173
pub const margin_kern_node: i32 = 40i32;
// §173
pub const margin_kern_node_size: i32 = 3i32;
// §173
pub const max_hlist_stack: i32 = 512i32;
// §173
pub const no_lig_code: i32 = 6i32;
// §173
pub const right_side: i32 = 1i32;
// §173
pub const rp_code_base: i32 = 3i32;
// §173
pub const sh_bs_code_base: i32 = 9i32;
// §173
pub const st_bs_code_base: i32 = 8i32;
// §173
pub const tag_code: i32 = 5i32;
// §175
pub const inf_penalty: i32 = 10000i32;
// §175
pub const penalty_node: i32 = 12i32;
// §177
pub const unset_node: i32 = 13i32;
// §180
pub const active: i32 = 4999992i32;
// §180
pub const adjust_head: i32 = 4999994i32;
// §180
pub const align_head: i32 = 4999991i32;
// §180
pub const backup_head: i32 = 4999986i32;
// §180
pub const contrib_head: i32 = 4999998i32;
// §180
pub const end_span: i32 = 4999990i32;
// §180
pub const fil_glue: i32 = 4i32;
// §180
pub const fil_neg_glue: i32 = 16i32;
// §180
pub const fill_glue: i32 = 8i32;
// §180
pub const garbage: i32 = 4999987i32;
// §180
pub const hi_mem_stat_min: i32 = 4999985i32;
// §180
pub const hi_mem_stat_usage: i32 = 15i32;
// §180
pub const hold_head: i32 = 4999995i32;
// §180
pub const lig_trick: i32 = 4999987i32;
// §180
pub const lo_mem_stat_max: i32 = 19i32;
// §180
pub const null_list: i32 = 4999988i32;
// §180
pub const omit_template: i32 = 4999989i32;
// §180
pub const page_head: i32 = 4999997i32;
// §180
pub const page_ins_head: i32 = 4999999i32;
// §180
pub const pre_adjust_head: i32 = 4999985i32;
// §180
pub const ss_glue: i32 = 12i32;
// §180
pub const temp_head: i32 = 4999996i32;
// §180
pub const zero_glue: i32 = 0i32;
// §225
pub const active_char: i32 = 13i32;
// §225
pub const car_ret: i32 = 5i32;
// §225
pub const comment: i32 = 14i32;
// §225
pub const delim_num: i32 = 15i32;
// §225
pub const end_match: i32 = 14i32;
// §225
pub const endv: i32 = 9i32;
// §225
pub const escape: i32 = 0i32;
// §225
pub const ignore: i32 = 9i32;
// §225
pub const invalid_char: i32 = 15i32;
// §225
pub const left_brace: i32 = 1i32;
// §225
pub const letter: i32 = 11i32;
// §225
pub const mac_param: i32 = 6i32;
// §225
pub const match_: i32 = 13i32;
// §225
pub const math_shift: i32 = 3i32;
// §225
pub const max_char_code: i32 = 15i32;
// §225
pub const other_char: i32 = 12i32;
// §225
pub const out_param: i32 = 5i32;
// §225
pub const par_end: i32 = 13i32;
// §225
pub const relax: i32 = 0i32;
// §225
pub const right_brace: i32 = 2i32;
// §225
pub const spacer: i32 = 10i32;
// §225
pub const stop: i32 = 14i32;
// §225
pub const sub_mark: i32 = 8i32;
// §225
pub const sup_mark: i32 = 7i32;
// §225
pub const tab_mark: i32 = 4i32;
// §226
pub const above: i32 = 52i32;
// §226
pub const accent: i32 = 45i32;
// §226
pub const after_assignment: i32 = 40i32;
// §226
pub const after_group: i32 = 41i32;
// §226
pub const begin_group: i32 = 61i32;
// §226
pub const break_penalty: i32 = 42i32;
// §226
pub const case_shift: i32 = 57i32;
// §226
pub const char_given: i32 = 68i32;
// §226
pub const char_num: i32 = 16i32;
// §226
pub const discretionary: i32 = 47i32;
// §226
pub const end_cs_name: i32 = 67i32;
// §226
pub const end_group: i32 = 62i32;
// §226
pub const eq_no: i32 = 48i32;
// §226
pub const ex_space: i32 = 64i32;
// §226
pub const extension: i32 = 59i32;
// §226
pub const halign: i32 = 32i32;
// §226
pub const hmove: i32 = 21i32;
// §226
pub const hrule: i32 = 36i32;
// §226
pub const hskip: i32 = 26i32;
// §226
pub const ignore_spaces: i32 = 39i32;
// §226
pub const in_stream: i32 = 60i32;
// §226
pub const insert: i32 = 37i32;
// §226
pub const ital_corr: i32 = 44i32;
// §226
pub const kern: i32 = 29i32;
// §226
pub const last_item: i32 = 70i32;
// §226
pub const leader_ship: i32 = 31i32;
// §226
pub const left_right: i32 = 49i32;
// §226
pub const limit_switch: i32 = 51i32;
// §226
pub const make_box: i32 = 20i32;
// §226
pub const mark: i32 = 18i32;
// §226
pub const math_accent: i32 = 46i32;
// §226
pub const math_char_num: i32 = 17i32;
// §226
pub const math_choice: i32 = 54i32;
// §226
pub const math_comp: i32 = 50i32;
// §226
pub const math_given: i32 = 69i32;
// §226
pub const math_style: i32 = 53i32;
// §226
pub const max_non_prefixed_command: i32 = 70i32;
// §226
pub const message: i32 = 58i32;
// §226
pub const min_internal: i32 = 68i32;
// §226
pub const mkern: i32 = 30i32;
// §226
pub const mskip: i32 = 28i32;
// §226
pub const no_align: i32 = 34i32;
// §226
pub const no_boundary: i32 = 65i32;
// §226
pub const non_script: i32 = 55i32;
// §226
pub const omit: i32 = 63i32;
// §226
pub const radical: i32 = 66i32;
// §226
pub const remove_item: i32 = 25i32;
// §226
pub const start_par: i32 = 43i32;
// §226
pub const un_hbox: i32 = 23i32;
// §226
pub const un_vbox: i32 = 24i32;
// §226
pub const vadjust: i32 = 38i32;
// §226
pub const valign: i32 = 33i32;
// §226
pub const vcenter: i32 = 56i32;
// §226
pub const vmove: i32 = 22i32;
// §226
pub const vrule: i32 = 35i32;
// §226
pub const vskip: i32 = 27i32;
// §226
pub const xray: i32 = 19i32;
// §227
pub const advance: i32 = 90i32;
// §227
pub const assign_dimen: i32 = 74i32;
// §227
pub const assign_font_dimen: i32 = 77i32;
// §227
pub const assign_font_int: i32 = 78i32;
// §227
pub const assign_glue: i32 = 75i32;
// §227
pub const assign_int: i32 = 73i32;
// §227
pub const assign_mu_glue: i32 = 76i32;
// §227
pub const assign_toks: i32 = 72i32;
// §227
pub const def: i32 = 97i32;
// §227
pub const def_code: i32 = 85i32;
// §227
pub const def_family: i32 = 86i32;
// §227
pub const def_font: i32 = 88i32;
// §227
pub const divide: i32 = 92i32;
// §227
pub const hyph_data: i32 = 99i32;
// §227
pub const let_: i32 = 94i32;
// §227
pub const letterspace_font: i32 = 101i32;
// §227
pub const max_command: i32 = 103i32;
// §227
pub const max_internal: i32 = 89i32;
// §227
pub const multiply: i32 = 91i32;
// §227
pub const partoken_name: i32 = 103i32;
// §227
pub const pdf_copy_font: i32 = 102i32;
// §227
pub const prefix: i32 = 93i32;
// §227
pub const read_to_cs: i32 = 96i32;
// §227
pub const register: i32 = 89i32;
// §227
pub const set_aux: i32 = 79i32;
// §227
pub const set_box: i32 = 98i32;
// §227
pub const set_box_dimen: i32 = 83i32;
// §227
pub const set_font: i32 = 87i32;
// §227
pub const set_interaction: i32 = 100i32;
// §227
pub const set_page_dimen: i32 = 81i32;
// §227
pub const set_page_int: i32 = 82i32;
// §227
pub const set_prev_graf: i32 = 80i32;
// §227
pub const set_shape: i32 = 84i32;
// §227
pub const shorthand_def: i32 = 95i32;
// §227
pub const toks_register: i32 = 71i32;
// §228
pub const box_ref: i32 = 122i32;
// §228
pub const call: i32 = 114i32;
// §228
pub const convert: i32 = 111i32;
// §228
pub const cs_name: i32 = 110i32;
// §228
pub const data: i32 = 123i32;
// §228
pub const dont_expand: i32 = 119i32;
// §228
pub const end_template: i32 = 118i32;
// §228
pub const expand_after: i32 = 105i32;
// §228
pub const fi_or_else: i32 = 109i32;
// §228
pub const glue_ref: i32 = 120i32;
// §228
pub const if_test: i32 = 108i32;
// §228
pub const input: i32 = 107i32;
// §228
pub const long_call: i32 = 115i32;
// §228
pub const long_outer_call: i32 = 117i32;
// §228
pub const no_expand: i32 = 106i32;
// §228
pub const outer_call: i32 = 116i32;
// §228
pub const shape_ref: i32 = 121i32;
// §228
pub const the: i32 = 112i32;
// §228
pub const top_bot_mark: i32 = 113i32;
// §228
pub const undefined_cs: i32 = 104i32;
// §229
pub const hmode: i32 = 105i32;
// §229
pub const mmode: i32 = 209i32;
// §229
pub const vmode: i32 = 1i32;
// §239
pub const level_one: i32 = 1i32;
// §239
pub const level_zero: i32 = 0i32;
// §240
pub const active_base: i32 = 1i32;
// §240
pub const end_write: i32 = 15522i32;
// §240
pub const font_id_base: i32 = 17626i32;
// §240
pub const frozen_control_sequence: i32 = 15514i32;
// §240
pub const frozen_cr: i32 = 15515i32;
// §240
pub const frozen_dont_expand: i32 = 15523i32;
// §240
pub const frozen_end_group: i32 = 15516i32;
// §240
pub const frozen_end_template: i32 = 15519i32;
// §240
pub const frozen_endv: i32 = 15520i32;
// §240
pub const frozen_fi: i32 = 15518i32;
// §240
pub const frozen_null_font: i32 = 17626i32;
// §240
pub const frozen_primitive: i32 = 15525i32;
// §240
pub const frozen_protection: i32 = 15514i32;
// §240
pub const frozen_relax: i32 = 15521i32;
// §240
pub const frozen_right: i32 = 15517i32;
// §240
pub const glue_base: i32 = 26628i32;
// §240
pub const hash_base: i32 = 514i32;
// §240
pub const max_font_max: i32 = 9000i32;
// §240
pub const null_cs: i32 = 513i32;
// §240
pub const prim_eqtb_base: i32 = 15526i32;
// §240
pub const prim_size: i32 = 2100i32;
// §240
pub const single_base: i32 = 257i32;
// §240
pub const undefined_control_sequence: i32 = 26627i32;
// §242
pub const above_display_short_skip_code: i32 = 5i32;
// §242
pub const above_display_skip_code: i32 = 3i32;
// §242
pub const baseline_skip_code: i32 = 1i32;
// §242
pub const below_display_short_skip_code: i32 = 6i32;
// §242
pub const below_display_skip_code: i32 = 4i32;
// §242
pub const left_skip_code: i32 = 7i32;
// §242
pub const line_skip_code: i32 = 0i32;
// §242
pub const local_base: i32 = 27158i32;
// §242
pub const med_mu_skip_code: i32 = 16i32;
// §242
pub const mu_skip_base: i32 = 26902i32;
// §242
pub const par_fill_skip_code: i32 = 14i32;
// §242
pub const par_skip_code: i32 = 2i32;
// §242
pub const right_skip_code: i32 = 8i32;
// §242
pub const skip_base: i32 = 26646i32;
// §242
pub const space_skip_code: i32 = 12i32;
// §242
pub const split_top_skip_code: i32 = 10i32;
// §242
pub const tab_skip_code: i32 = 11i32;
// §242
pub const thick_mu_skip_code: i32 = 17i32;
// §242
pub const thin_mu_skip_code: i32 = 15i32;
// §242
pub const top_skip_code: i32 = 9i32;
// §242
pub const xspace_skip_code: i32 = 13i32;
// §248
pub const box_base: i32 = 27433i32;
// §248
pub const cat_code_base: i32 = 27741i32;
// §248
pub const char_sub_code_base: i32 = 29021i32;
// §248
pub const club_penalties_loc: i32 = 27430i32;
// §248
pub const cur_font_loc: i32 = 27689i32;
// §248
pub const display_widow_penalties_loc: i32 = 27432i32;
// §248
pub const err_help_loc: i32 = 27167i32;
// §248
pub const etex_pen_base: i32 = 27429i32;
// §248
pub const etex_pens: i32 = 27433i32;
// §248
pub const every_cr_loc: i32 = 27166i32;
// §248
pub const every_display_loc: i32 = 27162i32;
// §248
pub const every_eof_loc: i32 = 27172i32;
// §248
pub const every_hbox_loc: i32 = 27163i32;
// §248
pub const every_job_loc: i32 = 27165i32;
// §248
pub const every_math_loc: i32 = 27161i32;
// §248
pub const every_par_loc: i32 = 27160i32;
// §248
pub const every_vbox_loc: i32 = 27164i32;
// §248
pub const int_base: i32 = 29277i32;
// §248
pub const inter_line_penalties_loc: i32 = 27429i32;
// §248
pub const lc_code_base: i32 = 27997i32;
// §248
pub const math_code_base: i32 = 28765i32;
// §248
pub const math_font_base: i32 = 27693i32;
// §248
pub const output_routine_loc: i32 = 27159i32;
// §248
pub const par_shape_loc: i32 = 27158i32;
// §248
pub const pdf_page_attr_loc: i32 = 27169i32;
// §248
pub const pdf_page_resources_loc: i32 = 27170i32;
// §248
pub const pdf_pages_attr_loc: i32 = 27168i32;
// §248
pub const pdf_pk_mode_loc: i32 = 27171i32;
// §248
pub const sf_code_base: i32 = 28509i32;
// §248
pub const toks_base: i32 = 27173i32;
// §248
pub const uc_code_base: i32 = 28253i32;
// §248
pub const widow_penalties_loc: i32 = 27431i32;
// §248
pub const xchr_code_base: i32 = 27691i32;
// §248
pub const xord_code_base: i32 = 27690i32;
// §248
pub const xprn_code_base: i32 = 27692i32;
// §250
pub const null_font: i32 = 0i32;
// §250
pub const var_code: i32 = 28672i32;
// §254
pub const adj_demerits_code: i32 = 16i32;
// §254
pub const bin_op_penalty_code: i32 = 9i32;
// §254
pub const broken_penalty_code: i32 = 8i32;
// §254
pub const char_sub_def_max_code: i32 = 56i32;
// §254
pub const char_sub_def_min_code: i32 = 55i32;
// §254
pub const club_penalty_code: i32 = 5i32;
// §254
pub const count_base: i32 = 29391i32;
// §254
pub const cur_fam_code: i32 = 44i32;
// §254
pub const day_code: i32 = 21i32;
// §254
pub const default_hyphen_char_code: i32 = 46i32;
// §254
pub const default_skew_char_code: i32 = 47i32;
// §254
pub const del_code_base: i32 = 29647i32;
// §254
pub const delimiter_factor_code: i32 = 18i32;
// §254
pub const dimen_base: i32 = 29903i32;
// §254
pub const display_widow_penalty_code: i32 = 7i32;
// §254
pub const double_hyphen_demerits_code: i32 = 14i32;
// §254
pub const end_line_char_code: i32 = 48i32;
// §254
pub const error_context_lines_code: i32 = 54i32;
// §254
pub const escape_char_code: i32 = 45i32;
// §254
pub const etex_int_base: i32 = 102i32;
// §254
pub const ex_hyphen_penalty_code: i32 = 4i32;
// §254
pub const final_hyphen_demerits_code: i32 = 15i32;
// §254
pub const floating_penalty_code: i32 = 42i32;
// §254
pub const global_defs_code: i32 = 43i32;
// §254
pub const hang_after_code: i32 = 41i32;
// §254
pub const hbadness_code: i32 = 26i32;
// §254
pub const holding_inserts_code: i32 = 53i32;
// §254
pub const hyphen_penalty_code: i32 = 3i32;
// §254
pub const ignore_primitive_error_code: i32 = 111i32;
// §254
pub const inter_line_penalty_code: i32 = 13i32;
// §254
pub const language_code: i32 = 50i32;
// §254
pub const last_line_fit_code: i32 = 108i32;
// §254
pub const left_hyphen_min_code: i32 = 51i32;
// §254
pub const line_penalty_code: i32 = 2i32;
// §254
pub const looseness_code: i32 = 19i32;
// §254
pub const mag_code: i32 = 17i32;
// §254
pub const max_dead_cycles_code: i32 = 40i32;
// §254
pub const month_code: i32 = 22i32;
// §254
pub const mubyte_in_code: i32 = 61i32;
// §254
pub const mubyte_log_code: i32 = 63i32;
// §254
pub const mubyte_out_code: i32 = 62i32;
// §254
pub const new_line_char_code: i32 = 49i32;
// §254
pub const output_penalty_code: i32 = 39i32;
// §254
pub const partoken_context_code: i32 = 59i32;
// §254
pub const pausing_code: i32 = 28i32;
// §254
pub const pdf_adjust_interword_glue_code: i32 = 87i32;
// §254
pub const pdf_adjust_spacing_code: i32 = 83i32;
// §254
pub const pdf_append_kern_code: i32 = 89i32;
// §254
pub const pdf_compress_level_code: i32 = 66i32;
// §254
pub const pdf_decimal_digits_code: i32 = 67i32;
// §254
pub const pdf_draftmode_code: i32 = 91i32;
// §254
pub const pdf_force_pagebox_code: i32 = 76i32;
// §254
pub const pdf_gamma_code: i32 = 79i32;
// §254
pub const pdf_gen_tounicode_code: i32 = 90i32;
// §254
pub const pdf_image_apply_gamma_code: i32 = 82i32;
// §254
pub const pdf_image_gamma_code: i32 = 80i32;
// §254
pub const pdf_image_hicolor_code: i32 = 81i32;
// §254
pub const pdf_image_resolution_code: i32 = 69i32;
// §254
pub const pdf_inclusion_copy_font_code: i32 = 92i32;
// §254
pub const pdf_inclusion_errorlevel_code: i32 = 78i32;
// §254
pub const pdf_info_omit_date_code: i32 = 96i32;
// §254
pub const pdf_major_version_code: i32 = 74i32;
// §254
pub const pdf_minor_version_code: i32 = 75i32;
// §254
pub const pdf_move_chars_code: i32 = 68i32;
// §254
pub const pdf_objcompresslevel_code: i32 = 86i32;
// §254
pub const pdf_omit_charset_code: i32 = 98i32;
// §254
pub const pdf_omit_info_dict_code: i32 = 99i32;
// §254
pub const pdf_omit_procset_code: i32 = 100i32;
// §254
pub const pdf_option_always_use_pdfpagebox_code: i32 = 72i32;
// §254
pub const pdf_option_pdf_inclusion_errorlevel_code: i32 = 73i32;
// §254
pub const pdf_output_code: i32 = 65i32;
// §254
pub const pdf_pagebox_code: i32 = 77i32;
// §254
pub const pdf_pk_resolution_code: i32 = 70i32;
// §254
pub const pdf_prepend_kern_code: i32 = 88i32;
// §254
pub const pdf_protrude_chars_code: i32 = 84i32;
// §254
pub const pdf_ptex_use_underscore_code: i32 = 101i32;
// §254
pub const pdf_suppress_ptex_info_code: i32 = 97i32;
// §254
pub const pdf_suppress_warning_dup_dest_code: i32 = 93i32;
// §254
pub const pdf_suppress_warning_dup_map_code: i32 = 94i32;
// §254
pub const pdf_suppress_warning_page_group_code: i32 = 95i32;
// §254
pub const pdf_tracing_fonts_code: i32 = 85i32;
// §254
pub const pdf_unique_resname_code: i32 = 71i32;
// §254
pub const post_display_penalty_code: i32 = 12i32;
// §254
pub const pre_display_direction_code: i32 = 107i32;
// §254
pub const pre_display_penalty_code: i32 = 11i32;
// §254
pub const pretolerance_code: i32 = 0i32;
// §254
pub const rel_penalty_code: i32 = 10i32;
// §254
pub const right_hyphen_min_code: i32 = 52i32;
// §254
pub const saving_hyph_codes_code: i32 = 110i32;
// §254
pub const saving_vdiscards_code: i32 = 109i32;
// §254
pub const show_box_breadth_code: i32 = 24i32;
// §254
pub const show_box_depth_code: i32 = 25i32;
// §254
pub const show_stream_code: i32 = 60i32;
// §254
pub const spec_out_code: i32 = 64i32;
// §254
pub const synctex_code: i32 = 113i32;
// §254
pub const time_code: i32 = 20i32;
// §254
pub const tolerance_code: i32 = 1i32;
// §254
pub const tracing_assigns_code: i32 = 102i32;
// §254
pub const tracing_char_sub_def_code: i32 = 57i32;
// §254
pub const tracing_commands_code: i32 = 36i32;
// §254
pub const tracing_groups_code: i32 = 103i32;
// §254
pub const tracing_ifs_code: i32 = 104i32;
// §254
pub const tracing_lost_chars_code: i32 = 35i32;
// §254
pub const tracing_macros_code: i32 = 30i32;
// §254
pub const tracing_nesting_code: i32 = 106i32;
// §254
pub const tracing_online_code: i32 = 29i32;
// §254
pub const tracing_output_code: i32 = 34i32;
// §254
pub const tracing_pages_code: i32 = 33i32;
// §254
pub const tracing_paragraphs_code: i32 = 32i32;
// §254
pub const tracing_restores_code: i32 = 37i32;
// §254
pub const tracing_scan_tokens_code: i32 = 105i32;
// §254
pub const tracing_stack_levels_code: i32 = 58i32;
// §254
pub const tracing_stats_code: i32 = 31i32;
// §254
pub const uc_hyph_code: i32 = 38i32;
// §254
pub const vbadness_code: i32 = 27i32;
// §254
pub const widow_penalty_code: i32 = 6i32;
// §254
pub const year_code: i32 = 23i32;
// §265
pub const box_max_depth_code: i32 = 7i32;
// §265
pub const delimiter_shortfall_code: i32 = 10i32;
// §265
pub const display_indent_code: i32 = 15i32;
// §265
pub const display_width_code: i32 = 14i32;
// §265
pub const emergency_stretch_code: i32 = 20i32;
// §265
pub const eqtb_size: i32 = 30192i32;
// §265
pub const h_offset_code: i32 = 18i32;
// §265
pub const hang_indent_code: i32 = 17i32;
// §265
pub const hfuzz_code: i32 = 8i32;
// §265
pub const hsize_code: i32 = 3i32;
// §265
pub const line_skip_limit_code: i32 = 2i32;
// §265
pub const math_surround_code: i32 = 1i32;
// §265
pub const max_depth_code: i32 = 5i32;
// §265
pub const null_delimiter_space_code: i32 = 11i32;
// §265
pub const overfull_rule_code: i32 = 16i32;
// §265
pub const par_indent_code: i32 = 0i32;
// §265
pub const pdf_dest_margin_code: i32 = 26i32;
// §265
pub const pdf_each_line_depth_code: i32 = 31i32;
// §265
pub const pdf_each_line_height_code: i32 = 30i32;
// §265
pub const pdf_first_line_height_code: i32 = 28i32;
// §265
pub const pdf_h_origin_code: i32 = 21i32;
// §265
pub const pdf_ignored_dimen_code: i32 = 32i32;
// §265
pub const pdf_last_line_depth_code: i32 = 29i32;
// §265
pub const pdf_link_margin_code: i32 = 25i32;
// §265
pub const pdf_page_height_code: i32 = 24i32;
// §265
pub const pdf_page_width_code: i32 = 23i32;
// §265
pub const pdf_px_dimen_code: i32 = 33i32;
// §265
pub const pdf_thread_margin_code: i32 = 27i32;
// §265
pub const pdf_v_origin_code: i32 = 22i32;
// §265
pub const pre_display_size_code: i32 = 13i32;
// §265
pub const scaled_base: i32 = 29937i32;
// §265
pub const script_space_code: i32 = 12i32;
// §265
pub const split_max_depth_code: i32 = 6i32;
// §265
pub const v_offset_code: i32 = 19i32;
// §265
pub const vfuzz_code: i32 = 9i32;
// §265
pub const vsize_code: i32 = 4i32;
// §275
pub const biggest_char: i32 = 255i32;
// §275
pub const prim_base: i32 = 1i32;
// §275
pub const prim_prime: i32 = 1777i32;
// §275
pub const undefined_primitive: i32 = 0i32;
// §290
pub const insert_token: i32 = 2i32;
// §290
pub const level_boundary: i32 = 3i32;
// §290
pub const restore_old_value: i32 = 0i32;
// §290
pub const restore_sa: i32 = 4i32;
// §290
pub const restore_zero: i32 = 1i32;
// §291
pub const adjusted_hbox_group: i32 = 3i32;
// §291
pub const align_group: i32 = 6i32;
// §291
pub const bottom_level: i32 = 0i32;
// §291
pub const disc_group: i32 = 10i32;
// §291
pub const hbox_group: i32 = 2i32;
// §291
pub const insert_group: i32 = 11i32;
// §291
pub const math_choice_group: i32 = 13i32;
// §291
pub const math_group: i32 = 9i32;
// §291
pub const math_left_group: i32 = 16i32;
// §291
pub const math_shift_group: i32 = 15i32;
// §291
pub const no_align_group: i32 = 7i32;
// §291
pub const output_group: i32 = 8i32;
// §291
pub const semi_simple_group: i32 = 14i32;
// §291
pub const simple_group: i32 = 1i32;
// §291
pub const vbox_group: i32 = 4i32;
// §291
pub const vcenter_group: i32 = 12i32;
// §291
pub const vtop_group: i32 = 5i32;
// §311
pub const cs_token_flag: i32 = 4095i32;
// §311
pub const end_match_token: i32 = 3584i32;
// §311
pub const left_brace_limit: i32 = 512i32;
// §311
pub const match_token: i32 = 3328i32;
// §311
pub const other_token: i32 = 3072i32;
// §311
pub const protected_token: i32 = 3585i32;
// §311
pub const right_brace_limit: i32 = 768i32;
// §311
pub const space_token: i32 = 2592i32;
// §325
pub const mid_line: i32 = 1i32;
// §325
pub const new_line: i32 = 33i32;
// §325
pub const skip_blanks: i32 = 17i32;
// §327
pub const absorbing: i32 = 5i32;
// §327
pub const aligning: i32 = 4i32;
// §327
pub const defining: i32 = 2i32;
// §327
pub const matching: i32 = 3i32;
// §327
pub const skipping: i32 = 1i32;
// §329
pub const backed_up: i32 = 3i32;
// §329
pub const every_cr_text: i32 = 13i32;
// §329
pub const every_display_text: i32 = 9i32;
// §329
pub const every_eof_text: i32 = 19i32;
// §329
pub const every_hbox_text: i32 = 10i32;
// §329
pub const every_job_text: i32 = 12i32;
// §329
pub const every_math_text: i32 = 8i32;
// §329
pub const every_par_text: i32 = 7i32;
// §329
pub const every_vbox_text: i32 = 11i32;
// §329
pub const inserted: i32 = 4i32;
// §329
pub const macro_: i32 = 5i32;
// §329
pub const mark_text: i32 = 14i32;
// §329
pub const output_text: i32 = 6i32;
// §329
pub const parameter: i32 = 0i32;
// §329
pub const token_list: i32 = 0i32;
// §329
pub const u_template: i32 = 1i32;
// §329
pub const v_template: i32 = 2i32;
// §329
pub const write_text: i32 = 20i32;
// §381
pub const no_expand_flag: i32 = 257i32;
// §409
pub const bot_mark_code: i32 = 2i32;
// §409
pub const first_mark_code: i32 = 1i32;
// §409
pub const marks_code: i32 = 5i32;
// §409
pub const split_bot_mark_code: i32 = 4i32;
// §409
pub const split_first_mark_code: i32 = 3i32;
// §409
pub const top_mark_code: i32 = 0i32;
// §437
pub const dimen_val: i32 = 1i32;
// §437
pub const glue_val: i32 = 2i32;
// §437
pub const ident_val: i32 = 4i32;
// §437
pub const int_val: i32 = 0i32;
// §437
pub const mu_val: i32 = 3i32;
// §437
pub const tok_val: i32 = 5i32;
// §443
pub const badness_code: i32 = 5i32;
// §443
pub const eTeX_dim: i32 = 28i32;
// §443
pub const eTeX_expr: i32 = 39i32;
// §443
pub const eTeX_glue: i32 = 37i32;
// §443
pub const eTeX_mu: i32 = 38i32;
// §443
pub const elapsed_time_code: i32 = 16i32;
// §443
pub const input_line_no_code: i32 = 4i32;
// §443
pub const last_node_type_code: i32 = 3i32;
// §443
pub const pdf_last_annot_code: i32 = 11i32;
// §443
pub const pdf_last_link_code: i32 = 19i32;
// §443
pub const pdf_last_obj_code: i32 = 7i32;
// §443
pub const pdf_last_x_pos_code: i32 = 12i32;
// §443
pub const pdf_last_xform_code: i32 = 8i32;
// §443
pub const pdf_last_ximage_code: i32 = 9i32;
// §443
pub const pdf_last_ximage_colordepth_code: i32 = 15i32;
// §443
pub const pdf_last_ximage_pages_code: i32 = 10i32;
// §443
pub const pdf_last_y_pos_code: i32 = 13i32;
// §443
pub const pdf_retval_code: i32 = 14i32;
// §443
pub const pdf_shell_escape_code: i32 = 17i32;
// §443
pub const pdftex_version_code: i32 = 6i32;
// §443
pub const random_seed_code: i32 = 18i32;
// §448
pub const max_dimen: i32 = 1073741823i32;
// §465
pub const alpha_token: i32 = 3168i32;
// §465
pub const continental_point_token: i32 = 3116i32;
// §465
pub const hex_token: i32 = 3106i32;
// §465
pub const octal_token: i32 = 3111i32;
// §465
pub const point_token: i32 = 3118i32;
// §472
pub const A_token: i32 = 2881i32;
// §472
pub const infinity: i32 = 2147483647i32;
// §472
pub const other_A_token: i32 = 3137i32;
// §472
pub const zero_token: i32 = 3120i32;
// §490
pub const default_rule: i32 = 26214i32;
// §495
pub const eTeX_revision_code: i32 = 5i32;
// §495
pub const expanded_code: i32 = 6i32;
// §495
pub const font_name_code: i32 = 4i32;
// §495
pub const job_name_code: i32 = 33i32;
// §495
pub const left_margin_kern_code: i32 = 16i32;
// §495
pub const meaning_code: i32 = 3i32;
// §495
pub const normal_deviate_code: i32 = 30i32;
// §495
pub const number_code: i32 = 0i32;
// §495
pub const pdf_colorstack_init_code: i32 = 19i32;
// §495
pub const pdf_creation_date_code: i32 = 22i32;
// §495
pub const pdf_escape_hex_code: i32 = 20i32;
// §495
pub const pdf_escape_name_code: i32 = 15i32;
// §495
pub const pdf_escape_string_code: i32 = 14i32;
// §495
pub const pdf_file_dump_code: i32 = 26i32;
// §495
pub const pdf_file_mod_date_code: i32 = 23i32;
// §495
pub const pdf_file_size_code: i32 = 24i32;
// §495
pub const pdf_font_name_code: i32 = 9i32;
// §495
pub const pdf_font_objnum_code: i32 = 10i32;
// §495
pub const pdf_font_size_code: i32 = 11i32;
// §495
pub const pdf_insert_ht_code: i32 = 31i32;
// §495
pub const pdf_last_match_code: i32 = 28i32;
// §495
pub const pdf_match_code: i32 = 27i32;
// §495
pub const pdf_mdfive_sum_code: i32 = 25i32;
// §495
pub const pdf_page_ref_code: i32 = 12i32;
// §495
pub const pdf_strcmp_code: i32 = 18i32;
// §495
pub const pdf_unescape_hex_code: i32 = 21i32;
// §495
pub const pdf_xform_name_code: i32 = 13i32;
// §495
pub const pdf_ximage_bbox_code: i32 = 32i32;
// §495
pub const pdftex_banner_code: i32 = 8i32;
// §495
pub const pdftex_revision_code: i32 = 7i32;
// §495
pub const right_margin_kern_code: i32 = 17i32;
// §495
pub const roman_numeral_code: i32 = 1i32;
// §495
pub const string_code: i32 = 2i32;
// §495
pub const uniform_deviate_code: i32 = 29i32;
// §507
pub const closed: i32 = 2i32;
// §507
pub const just_open: i32 = 1i32;
// §514
pub const if_case_code: i32 = 16i32;
// §514
pub const if_cat_code: i32 = 1i32;
// §514
pub const if_char_code: i32 = 0i32;
// §514
pub const if_dim_code: i32 = 3i32;
// §514
pub const if_eof_code: i32 = 13i32;
// §514
pub const if_false_code: i32 = 15i32;
// §514
pub const if_hbox_code: i32 = 10i32;
// §514
pub const if_hmode_code: i32 = 6i32;
// §514
pub const if_inner_code: i32 = 8i32;
// §514
pub const if_int_code: i32 = 2i32;
// §514
pub const if_mmode_code: i32 = 7i32;
// §514
pub const if_odd_code: i32 = 4i32;
// §514
pub const if_pdfprimitive_code: i32 = 21i32;
// §514
pub const if_true_code: i32 = 14i32;
// §514
pub const if_vbox_code: i32 = 11i32;
// §514
pub const if_vmode_code: i32 = 5i32;
// §514
pub const if_void_code: i32 = 9i32;
// §514
pub const ifx_code: i32 = 12i32;
// §514
pub const unless_code: i32 = 32i32;
// §516
pub const else_code: i32 = 3i32;
// §516
pub const fi_code: i32 = 2i32;
// §516
pub const if_code: i32 = 1i32;
// §516
pub const if_node_size: i32 = 2i32;
// §516
pub const or_code: i32 = 4i32;
// §547
pub const format_default_length: i32 = 20i32;
// §547
pub const format_extension: i32 = 951i32;
// §571
pub const ext_tag: i32 = 3i32;
// §571
pub const lig_tag: i32 = 1i32;
// §571
pub const list_tag: i32 = 2i32;
// §572
pub const kern_flag: i32 = 128i32;
// §572
pub const stop_flag: i32 = 128i32;
// §574
pub const extra_space_code: i32 = 7i32;
// §574
pub const quad_code: i32 = 6i32;
// §574
pub const slant_code: i32 = 1i32;
// §574
pub const space_code: i32 = 2i32;
// §574
pub const space_shrink_code: i32 = 4i32;
// §574
pub const x_height_code: i32 = 5i32;
// §576
pub const non_address: i32 = 0i32;
// §576
pub const non_char: i32 = 256i32;
// §614
pub const bop: i32 = 139i32;
// §614
pub const down1: i32 = 157i32;
// §614
pub const eop: i32 = 140i32;
// §614
pub const fnt1: i32 = 235i32;
// §614
pub const fnt_def1: i32 = 243i32;
// §614
pub const fnt_num_0: i32 = 171i32;
// §614
pub const nop: i32 = 138i32;
// §614
pub const pop: i32 = 142i32;
// §614
pub const post: i32 = 248i32;
// §614
pub const post_post: i32 = 249i32;
// §614
pub const pre: i32 = 247i32;
// §614
pub const push: i32 = 141i32;
// §614
pub const put_rule: i32 = 137i32;
// §614
pub const right1: i32 = 143i32;
// §614
pub const set1: i32 = 128i32;
// §614
pub const set_char_0: i32 = 0i32;
// §614
pub const set_rule: i32 = 132i32;
// §614
pub const w0: i32 = 147i32;
// §614
pub const w1: i32 = 148i32;
// §614
pub const x0: i32 = 152i32;
// §614
pub const x1: i32 = 153i32;
// §614
pub const xxx1: i32 = 239i32;
// §614
pub const xxx4: i32 = 242i32;
// §614
pub const y0: i32 = 161i32;
// §614
pub const y1: i32 = 162i32;
// §614
pub const z0: i32 = 166i32;
// §614
pub const z1: i32 = 167i32;
// §615
pub const id_byte: i32 = 2i32;
// §633
pub const movement_node_size: i32 = 3i32;
// §636
pub const d_fixed: i32 = 6i32;
// §636
pub const y_OK: i32 = 4i32;
// §636
pub const y_here: i32 = 1i32;
// §636
pub const yz_OK: i32 = 3i32;
// §636
pub const z_OK: i32 = 5i32;
// §636
pub const z_here: i32 = 2i32;
// §639
pub const none_seen: i32 = 0i32;
// §639
pub const y_seen: i32 = 6i32;
// §639
pub const z_seen: i32 = 12i32;
// §644
pub const dlist: i32 = 2i32;
// §644
pub const left_to_right: i32 = 0i32;
// §644
pub const reversed: i32 = 1i32;
// §644
pub const right_to_left: i32 = 1i32;
// §681
pub const no_zip: i32 = 0i32;
// §681
pub const zip_finish: i32 = 2i32;
// §681
pub const zip_writing: i32 = 1i32;
// §687
pub const pdf_new_line_char: i32 = 10i32;
// §688
pub const max_integer: i32 = 2147483647i32;
// §696
pub const colorstack_current: i32 = 3i32;
// §696
pub const colorstack_data: i32 = 1i32;
// §696
pub const colorstack_pop: i32 = 2i32;
// §696
pub const colorstack_push: i32 = 1i32;
// §696
pub const colorstack_set: i32 = 0i32;
// §696
pub const direct_always: i32 = 2i32;
// §696
pub const direct_page: i32 = 1i32;
// §696
pub const head_tab_max: i32 = 10i32;
// §696
pub const name_tree_kids_max: i32 = 6i32;
// §696
pub const obj_type_dest: i32 = 5i32;
// §696
pub const obj_type_font: i32 = 3i32;
// §696
pub const obj_type_obj: i32 = 7i32;
// §696
pub const obj_type_others: i32 = 0i32;
// §696
pub const obj_type_outline: i32 = 4i32;
// §696
pub const obj_type_page: i32 = 1i32;
// §696
pub const obj_type_pages: i32 = 2i32;
// §696
pub const obj_type_struct_dest: i32 = 6i32;
// §696
pub const obj_type_thread: i32 = 10i32;
// §696
pub const obj_type_xform: i32 = 8i32;
// §696
pub const obj_type_ximage: i32 = 9i32;
// §696
pub const pages_tree_kids_max: i32 = 6i32;
// §696
pub const pdf_action_goto: i32 = 1i32;
// §696
pub const pdf_action_page: i32 = 0i32;
// §696
pub const pdf_action_size: i32 = 4i32;
// §696
pub const pdf_action_thread: i32 = 2i32;
// §696
pub const pdf_action_user: i32 = 3i32;
// §696
pub const pdf_annot_node_size: i32 = 7i32;
// §696
pub const pdf_colorstack_getter_node_size: i32 = 2i32;
// §696
pub const pdf_colorstack_setter_node_size: i32 = 3i32;
// §696
pub const pdf_dest_fit: i32 = 1i32;
// §696
pub const pdf_dest_fitb: i32 = 4i32;
// §696
pub const pdf_dest_fitbh: i32 = 5i32;
// §696
pub const pdf_dest_fitbv: i32 = 6i32;
// §696
pub const pdf_dest_fith: i32 = 2i32;
// §696
pub const pdf_dest_fitr: i32 = 7i32;
// §696
pub const pdf_dest_fitv: i32 = 3i32;
// §696
pub const pdf_dest_node_size: i32 = 7i32;
// §696
pub const pdf_dest_xyz: i32 = 0i32;
// §696
pub const pdf_refobj_node_size: i32 = 2i32;
// §696
pub const pdf_refxform_node_size: i32 = 5i32;
// §696
pub const pdf_refximage_node_size: i32 = 5i32;
// §696
pub const pdf_restore_node_size: i32 = 2i32;
// §696
pub const pdf_save_node_size: i32 = 2i32;
// §696
pub const pdf_setmatrix_node_size: i32 = 2i32;
// §696
pub const pdf_thread_node_size: i32 = 7i32;
// §696
pub const pdfmem_bead_size: i32 = 5i32;
// §696
pub const pdfmem_obj_size: i32 = 4i32;
// §696
pub const pdfmem_outline_size: i32 = 8i32;
// §696
pub const pdfmem_xform_size: i32 = 6i32;
// §696
pub const pdfmem_ximage_size: i32 = 5i32;
// §696
pub const scan_special: i32 = 3i32;
// §696
pub const set_origin: i32 = 0i32;
// §696
pub const snap_node_size: i32 = 3i32;
// §704
pub const new_font_type: i32 = 0i32;
// §704
pub const real_font_type: i32 = 2i32;
// §704
pub const virtual_font_type: i32 = 1i32;
// §706
pub const non_existent_path: i32 = 1089i32;
// §711
pub const long_char: i32 = 242i32;
// §711
pub const put1: i32 = 133i32;
// §711
pub const vf_id: i32 = 202i32;
// §711
pub const vf_max_packet_length: i32 = 10000i32;
// §817
pub const additional: i32 = 1i32;
// §817
pub const exactly: i32 = 0i32;
// §824
pub const cal_expand_ratio: i32 = 2i32;
// §824
pub const subst_ex_font: i32 = 3i32;
// §858
pub const math_char: i32 = 1i32;
// §858
pub const math_text_char: i32 = 4i32;
// §858
pub const noad_size: i32 = 4i32;
// §858
pub const sub_box: i32 = 2i32;
// §858
pub const sub_mlist: i32 = 3i32;
// §859
pub const bin_noad: i32 = 18i32;
// §859
pub const close_noad: i32 = 21i32;
// §859
pub const inner_noad: i32 = 23i32;
// §859
pub const limits: i32 = 1i32;
// §859
pub const no_limits: i32 = 2i32;
// §859
pub const op_noad: i32 = 17i32;
// §859
pub const open_noad: i32 = 20i32;
// §859
pub const ord_noad: i32 = 16i32;
// §859
pub const punct_noad: i32 = 22i32;
// §859
pub const rel_noad: i32 = 19i32;
// §860
pub const default_code: i32 = 1073741824i32;
// §860
pub const fraction_noad: i32 = 25i32;
// §860
pub const fraction_noad_size: i32 = 6i32;
// §860
pub const radical_noad: i32 = 24i32;
// §860
pub const radical_noad_size: i32 = 5i32;
// §864
pub const accent_noad: i32 = 28i32;
// §864
pub const accent_noad_size: i32 = 5i32;
// §864
pub const left_noad: i32 = 30i32;
// §864
pub const middle_noad: i32 = 1i32;
// §864
pub const over_noad: i32 = 27i32;
// §864
pub const right_noad: i32 = 31i32;
// §864
pub const under_noad: i32 = 26i32;
// §864
pub const vcenter_noad: i32 = 29i32;
// §865
pub const display_style: i32 = 0i32;
// §865
pub const script_script_style: i32 = 6i32;
// §865
pub const script_style: i32 = 4i32;
// §865
pub const style_node: i32 = 14i32;
// §865
pub const style_node_size: i32 = 3i32;
// §865
pub const text_style: i32 = 2i32;
// §866
pub const choice_node: i32 = 15i32;
// §876
pub const script_script_size: i32 = 32i32;
// §876
pub const script_size: i32 = 16i32;
// §876
pub const text_size: i32 = 0i32;
// §877
pub const total_mathsy_params: i32 = 22i32;
// §878
pub const total_mathex_params: i32 = 13i32;
// §941
pub const math_spacing: i32 = 1315i32;
// §947
pub const align_stack_node_size: i32 = 6i32;
// §957
pub const cr_code: i32 = 257i32;
// §957
pub const cr_cr_code: i32 = 258i32;
// §957
pub const end_template_token: i32 = 19614i32;
// §957
pub const span_code: i32 = 256i32;
// §974
pub const span_node_size: i32 = 2i32;
// §994
pub const decent_fit: i32 = 2i32;
// §994
pub const loose_fit: i32 = 1i32;
// §994
pub const tight_fit: i32 = 3i32;
// §994
pub const very_loose_fit: i32 = 0i32;
// §996
pub const active_node_size_normal: i32 = 3i32;
// §996
pub const hyphenated: i32 = 1i32;
// §996
pub const last_active: i32 = 4999992i32;
// §996
pub const unhyphenated: i32 = 0i32;
// §998
pub const passive_node_size: i32 = 2i32;
// §999
pub const delta_node: i32 = 2i32;
// §999
pub const delta_node_size: i32 = 9i32;
// §1010
pub const awful_bad: i32 = 1073741823i32;
// §1152
pub const deplorable: i32 = 100000i32;
// §1158
pub const box_there: i32 = 2i32;
// §1158
pub const inserts_only: i32 = 1i32;
// §1159
pub const inserting: i32 = 0i32;
// §1159
pub const page_ins_node_size: i32 = 4i32;
// §1159
pub const split_up: i32 = 1i32;
// §1237
pub const fil_code: i32 = 0i32;
// §1237
pub const fil_neg_code: i32 = 3i32;
// §1237
pub const fill_code: i32 = 1i32;
// §1237
pub const mskip_code: i32 = 5i32;
// §1237
pub const skip_code: i32 = 4i32;
// §1237
pub const ss_code: i32 = 2i32;
// §1250
pub const box_code: i32 = 0i32;
// §1250
pub const box_flag: i32 = 1073741824i32;
// §1250
pub const copy_code: i32 = 1i32;
// §1250
pub const global_box_flag: i32 = 1073774592i32;
// §1250
pub const last_box_code: i32 = 2i32;
// §1250
pub const leader_flag: i32 = 1073807361i32;
// §1250
pub const ship_out_flag: i32 = 1073807360i32;
// §1250
pub const vsplit_code: i32 = 3i32;
// §1250
pub const vtop_code: i32 = 4i32;
// §1357
pub const above_code: i32 = 0i32;
// §1357
pub const atop_code: i32 = 2i32;
// §1357
pub const delimited_code: i32 = 3i32;
// §1357
pub const over_code: i32 = 1i32;
// §1401
pub const char_def_code: i32 = 0i32;
// §1401
pub const char_sub_def_code: i32 = 7i32;
// §1401
pub const count_def_code: i32 = 2i32;
// §1401
pub const dimen_def_code: i32 = 3i32;
// §1401
pub const math_char_def_code: i32 = 1i32;
// §1401
pub const mu_skip_def_code: i32 = 5i32;
// §1401
pub const skip_def_code: i32 = 4i32;
// §1401
pub const toks_def_code: i32 = 6i32;
// §1470
pub const show_box_code: i32 = 1i32;
// §1470
pub const show_code: i32 = 0i32;
// §1470
pub const show_lists_code: i32 = 3i32;
// §1470
pub const show_the_code: i32 = 2i32;
// §1522
pub const close_node: i32 = 2i32;
// §1522
pub const language_node: i32 = 5i32;
// §1522
pub const latespecial_node: i32 = 4i32;
// §1522
pub const mubyte_zero: i32 = 64i32;
// §1522
pub const open_node: i32 = 0i32;
// §1522
pub const open_node_size: i32 = 3i32;
// §1522
pub const special_node: i32 = 3i32;
// §1522
pub const write_node: i32 = 1i32;
// §1522
pub const write_node_size: i32 = 2i32;
// §1525
pub const immediate_code: i32 = 5i32;
// §1525
pub const pdf_annot_node: i32 = 15i32;
// §1525
pub const pdf_catalog_code: i32 = 25i32;
// §1525
pub const pdf_colorstack_node: i32 = 40i32;
// §1525
pub const pdf_dest_node: i32 = 19i32;
// §1525
pub const pdf_end_link_node: i32 = 17i32;
// §1525
pub const pdf_end_thread_node: i32 = 22i32;
// §1525
pub const pdf_fake_space_node: i32 = 47i32;
// §1525
pub const pdf_font_attr_code: i32 = 27i32;
// §1525
pub const pdf_font_expand_code: i32 = 34i32;
// §1525
pub const pdf_glyph_to_unicode_code: i32 = 39i32;
// §1525
pub const pdf_include_chars_code: i32 = 28i32;
// §1525
pub const pdf_info_code: i32 = 24i32;
// §1525
pub const pdf_interword_space_off_node: i32 = 46i32;
// §1525
pub const pdf_interword_space_on_node: i32 = 45i32;
// §1525
pub const pdf_lateliteral_node: i32 = 8i32;
// §1525
pub const pdf_literal_node: i32 = 7i32;
// §1525
pub const pdf_map_file_code: i32 = 29i32;
// §1525
pub const pdf_map_line_code: i32 = 30i32;
// §1525
pub const pdf_names_code: i32 = 26i32;
// §1525
pub const pdf_nobuiltin_tounicode_code: i32 = 44i32;
// §1525
pub const pdf_obj_code: i32 = 9i32;
// §1525
pub const pdf_outline_code: i32 = 18i32;
// §1525
pub const pdf_refobj_node: i32 = 10i32;
// §1525
pub const pdf_refxform_node: i32 = 12i32;
// §1525
pub const pdf_refximage_node: i32 = 14i32;
// §1525
pub const pdf_restore_node: i32 = 43i32;
// §1525
pub const pdf_running_link_off_node: i32 = 48i32;
// §1525
pub const pdf_running_link_on_node: i32 = 49i32;
// §1525
pub const pdf_save_node: i32 = 42i32;
// §1525
pub const pdf_save_pos_node: i32 = 23i32;
// §1525
pub const pdf_setmatrix_node: i32 = 41i32;
// §1525
pub const pdf_snap_ref_point_node: i32 = 36i32;
// §1525
pub const pdf_snapy_comp_node: i32 = 38i32;
// §1525
pub const pdf_snapy_node: i32 = 37i32;
// §1525
pub const pdf_space_font_code: i32 = 50i32;
// §1525
pub const pdf_start_link_node: i32 = 16i32;
// §1525
pub const pdf_start_thread_node: i32 = 21i32;
// §1525
pub const pdf_thread_node: i32 = 20i32;
// §1525
pub const pdf_trailer_code: i32 = 31i32;
// §1525
pub const pdf_trailer_id_code: i32 = 32i32;
// §1525
pub const pdf_xform_code: i32 = 11i32;
// §1525
pub const pdf_ximage_code: i32 = 13i32;
// §1525
pub const pdftex_first_extension_code: i32 = 7i32;
// §1525
pub const pdftex_last_extension_code: i32 = 50i32;
// §1525
pub const reset_timer_code: i32 = 33i32;
// §1525
pub const set_language_code: i32 = 6i32;
// §1525
pub const set_random_seed_code: i32 = 35i32;
// §1619
pub const end_write_token: i32 = 19617i32;
// §1650
pub const eTeX_state_base: i32 = 29389i32;
// §1650
pub const eTeX_version_code: i32 = 20i32;
// §1664
pub const current_group_level_code: i32 = 21i32;
// §1664
pub const current_group_type_code: i32 = 22i32;
// §1667
pub const current_if_branch_code: i32 = 25i32;
// §1667
pub const current_if_level_code: i32 = 23i32;
// §1667
pub const current_if_type_code: i32 = 24i32;
// §1670
pub const font_char_dp_code: i32 = 30i32;
// §1670
pub const font_char_ht_code: i32 = 29i32;
// §1670
pub const font_char_ic_code: i32 = 31i32;
// §1670
pub const font_char_wd_code: i32 = 28i32;
// §1673
pub const par_shape_dimen_code: i32 = 34i32;
// §1673
pub const par_shape_indent_code: i32 = 33i32;
// §1673
pub const par_shape_length_code: i32 = 32i32;
// §1676
pub const show_groups: i32 = 4i32;
// §1685
pub const show_tokens: i32 = 5i32;
// §1690
pub const show_ifs: i32 = 6i32;
// §1720
pub const edge_node: i32 = 14i32;
// §1720
pub const edge_node_size: i32 = 3i32;
// §1763
pub const if_cs_code: i32 = 18i32;
// §1763
pub const if_def_code: i32 = 17i32;
// §1763
pub const if_font_char_code: i32 = 19i32;
// §1763
pub const if_in_csname_code: i32 = 20i32;
// §1763
pub const if_pdfabs_dim_code: i32 = 23i32;
// §1763
pub const if_pdfabs_num_code: i32 = 22i32;
// §1784
pub const expr_add: i32 = 1i32;
// §1784
pub const expr_div: i32 = 4i32;
// §1784
pub const expr_mult: i32 = 3i32;
// §1784
pub const expr_none: i32 = 0i32;
// §1784
pub const expr_scale: i32 = 5i32;
// §1784
pub const expr_sub: i32 = 2i32;
// §1789
pub const expr_node_size: i32 = 4i32;
// §1802
pub const glue_shrink_code: i32 = 36i32;
// §1802
pub const glue_shrink_order_code: i32 = 27i32;
// §1802
pub const glue_stretch_code: i32 = 35i32;
// §1802
pub const glue_stretch_order_code: i32 = 26i32;
// §1806
pub const glue_to_mu_code: i32 = 38i32;
// §1806
pub const mu_to_glue_code: i32 = 37i32;
// §1816
pub const box_val: i32 = 4i32;
// §1816
pub const box_val_limit: i32 = 80i32;
// §1816
pub const dimen_val_limit: i32 = 32i32;
// §1816
pub const index_node_size: i32 = 9i32;
// §1816
pub const mark_val: i32 = 6i32;
// §1816
pub const mu_val_limit: i32 = 64i32;
// §1816
pub const tok_val_limit: i32 = 96i32;
// §1821
pub const mark_class_node_size: i32 = 4i32;
// §1821
pub const pointer_node_size: i32 = 2i32;
// §1821
pub const word_node_size: i32 = 3i32;
// §1826
pub const destroy_marks: i32 = 3i32;
// §1826
pub const fire_up_done: i32 = 2i32;
// §1826
pub const fire_up_init: i32 = 1i32;
// §1826
pub const vsplit_init: i32 = 0i32;
// §1843
pub const active_node_size_extended: i32 = 5i32;
// §1878
pub const eqtb_top: i32 = 630192i32;
// §1878
pub const hash_extra: i32 = 600000i32;
// §1878
pub const hash_top: i32 = 630192i32;
// §1880
pub const max_trie_op: i32 = 65535i32;
// §1916
pub const synctex_is_off: i32 = 2i32;
// §1916
pub const synctex_on: i32 = 1i32;
// §1916
pub const synctex_unknown: i32 = 0i32;
// §1936
pub const ssup_error_line: i32 = 255i32;
// §1956
pub const ls_cond_size: i32 = 1000i32;
// §1956
pub const ls_tag_size: i32 = 65535i32;
// §1965
pub const seg_size: i32 = 16383i32;
