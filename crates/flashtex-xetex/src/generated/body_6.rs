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
    /// It's tempting to remove the `overflow` stops in the following procedure;
    /// `new_trie_op` could return `min_quarterword` (thereby simply ignoring
    /// part of a hyphenation pattern) instead of aborting the job. However, that would
    /// lead to different hyphenation results on different installations of \TeX\
    /// using the same patterns. The `overflow` stops are necessary for portability
    /// of patterns.
    /// @<Declare procedures for preprocessing hyph...
    // §998
    pub fn new_trie_op(&mut self, mut d: small_number, mut n: small_number, mut v: quarterword) -> quarterword {
        let mut new_trie_op: quarterword = 0;
        let mut h: i32 = 0; // §998
        let mut u: quarterword = 0; // §998
        let mut l: i32 = 0; // §998
        'l_exit_f: {
            h = ((((((n).wrapping_add((313i32).wrapping_mul(d))).wrapping_add((361i32).wrapping_mul(v))).wrapping_add((1009i32).wrapping_mul(self.cur_lang))).wrapping_abs() % (trie_op_size).wrapping_add(trie_op_size))).wrapping_sub(trie_op_size);
            while true {
                {
                    l = (*self.trie_op_hash.at::<70223>(crate::ix::U(((h) + 35111) as usize)));
                    if (l == 0i32) {
                        {
                            if (self.trie_op_ptr == trie_op_size) {
                                self.overflow(66385i32, trie_op_size);
                            }
                            u = (*self.trie_used.at::<256>(crate::ix::U((self.cur_lang) as usize)));
                            if (u == max_trie_op) {
                                self.overflow(66386i32, 65535i32);
                            }
                            self.trie_op_ptr = (self.trie_op_ptr).wrapping_add(1i32);
                            u = (u).wrapping_add(1i32);
                            self.trie_used[crate::ix::U((self.cur_lang) as usize)] = u;
                            self.hyf_distance[crate::ix::U(((self.trie_op_ptr) - 1) as usize)] = d;
                            self.hyf_num[crate::ix::U(((self.trie_op_ptr) - 1) as usize)] = n;
                            self.hyf_next[crate::ix::U(((self.trie_op_ptr) - 1) as usize)] = v;
                            { let __ix1142 = self.trie_op_ptr; let __v1143 = self.cur_lang; self.trie_op_lang[crate::ix::U(((__ix1142) - 1) as usize)] = __v1143; }
                            { let __v1144 = self.trie_op_ptr; self.trie_op_hash[crate::ix::U(((h) + 35111) as usize)] = __v1144; }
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
    // §1002
    pub fn trie_node(&mut self, mut p: trie_pointer) -> trie_pointer {
        let mut trie_node: trie_pointer = 0;
        let mut h: trie_pointer = 0; // §1002
        let mut q: trie_pointer = 0; // §1002
        'l_exit_f: {
            h = ((((((*self.trie_c.at::<1100001>(crate::ix::U((p) as usize)))).wrapping_add((1009i32).wrapping_mul((*self.trie_o.at::<1100001>(crate::ix::U((p) as usize)))))).wrapping_add((2718i32).wrapping_mul((*self.trie_l.at::<1100001>(crate::ix::U((p) as usize)))))).wrapping_add((3142i32).wrapping_mul((*self.trie_r.at::<1100001>(crate::ix::U((p) as usize)))))).wrapping_abs() % trie_size);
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
    // §1003
    pub fn compress_trie(&mut self, mut p: trie_pointer) -> trie_pointer {
        let mut compress_trie: trie_pointer = 0;
        if (p == 0i32) {
            compress_trie = 0i32;
        } else {
            {
                { let __v1145 = self.compress_trie((*self.trie_l.at::<1100001>(crate::ix::U((p) as usize)))); self.trie_l[crate::ix::U((p) as usize)] = __v1145; }
                { let __v1146 = self.compress_trie((*self.trie_r.at::<1100001>(crate::ix::U((p) as usize)))); self.trie_r[crate::ix::U((p) as usize)] = __v1146; }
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
    // §1007
    pub fn first_fit(&mut self, mut p: trie_pointer) {
        let mut h: trie_pointer = 0; // §1007
        let mut z: trie_pointer = 0; // §1007
        let mut q: trie_pointer = 0; // §1007
        let mut c: UTF16_code = 0; // §1007
        let mut l: trie_pointer = 0; // §1007
        let mut r: trie_pointer = 0; // §1007
        let mut ll: i32 = 0; // §1007
        'l_found_f: {
            c = (*self.trie_c.at::<1100001>(crate::ix::U((p) as usize)));
            z = (*self.trie_min.at::<65536>(crate::ix::U((c) as usize)));
            while true {
                {
                    'l_not_found_f: {
                        h = (z).wrapping_sub(c);
                        // §1008
                        if (self.trie_max < (h).wrapping_add(self.max_hyph_char)) {
                            {
                                if (trie_size <= (h).wrapping_add(self.max_hyph_char)) {
                                    self.overflow(66387i32, trie_size);
                                }
                                loop {
                                    self.trie_max = (self.trie_max).wrapping_add(1i32);
                                    { let __ix1147 = self.trie_max; let __v1148 = false; self.trie_taken[crate::ix::U(((__ix1147) - 1) as usize)] = __v1148; }
                                    { let __ix1149 = self.trie_max; let __v1150 = (self.trie_max).wrapping_add(1i32); self.trie[crate::ix::U((__ix1149) as usize)].set_rh(__v1150); }
                                    { let __ix1151 = self.trie_max; let __v1152 = (self.trie_max).wrapping_sub(1i32); self.trie[crate::ix::U((__ix1151) as usize)].set_lh(__v1152); }
                                    if (self.trie_max == (h).wrapping_add(self.max_hyph_char)) { break; }
                                }
                            }
                        }
                        // §1007
                        if (*self.trie_taken.at::<1100000>(crate::ix::U(((h) - 1) as usize))) {
                            break 'l_not_found_f;
                        }
                        // §1009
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
                    // §1007
                    z = (*self.trie.at::<1100001>(crate::ix::U((z) as usize))).rh();
                }
            }
        }
        { let __v1153 = true; self.trie_taken[crate::ix::U(((h) - 1) as usize)] = __v1153; }
        // §1010
        self.trie_hash[crate::ix::U((p) as usize)] = h;
        q = p;
        loop {
            z = (h).wrapping_add((*self.trie_c.at::<1100001>(crate::ix::U((q) as usize))));
            l = (*self.trie.at::<1100001>(crate::ix::U((z) as usize))).lh();
            r = (*self.trie.at::<1100001>(crate::ix::U((z) as usize))).rh();
            self.trie[crate::ix::U((r) as usize)].set_lh(l);
            self.trie[crate::ix::U((l) as usize)].set_rh(r);
            self.trie[crate::ix::U((z) as usize)].set_rh(0i32);
            if (l < self.max_hyph_char) {
                {
                    if (z < self.max_hyph_char) {
                        ll = z;
                    } else {
                        ll = self.max_hyph_char;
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
    // §1011
    pub fn trie_pack(&mut self, mut p: trie_pointer) {
        let mut q: trie_pointer = 0; // §1011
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
    // §1013
    pub fn trie_fix(&mut self, mut p: trie_pointer) {
        let mut q: trie_pointer = 0; // §1013
        let mut c: UTF16_code = 0; // §1013
        let mut z: trie_pointer = 0; // §1013
        z = (*self.trie_hash.at::<1100001>(crate::ix::U((p) as usize)));
        loop {
            q = (*self.trie_l.at::<1100001>(crate::ix::U((p) as usize)));
            c = (*self.trie_c.at::<1100001>(crate::ix::U((p) as usize)));
            { let __v1154 = (*self.trie_hash.at::<1100001>(crate::ix::U((q) as usize))); self.trie[crate::ix::U(((z).wrapping_add(c)) as usize)].set_rh(__v1154); }
            self.trie[crate::ix::U(((z).wrapping_add(c)) as usize)].set_b1(c);
            { let __v1155 = (*self.trie_o.at::<1100001>(crate::ix::U((p) as usize))); self.trie[crate::ix::U(((z).wrapping_add(c)) as usize)].set_b0(__v1155); }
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
    // §1014
    pub fn new_patterns(&mut self) {
        let mut k: i32 = 0; // §1014
        let mut l: i32 = 0; // §1014
        let mut digit_sensed: bool = false; // §1014
        let mut v: quarterword = 0; // §1014
        let mut p: trie_pointer = 0; // §1014
        let mut q: trie_pointer = 0; // §1014
        let mut first_child: bool = false; // §1014
        let mut c: UTF16_code = 0; // §1014
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<9606998>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if self.trie_not_ready {
            {
                'l_done_f: {
                    if (__av_eqtb[crate::ix::U(((7892314i32) - 1) as usize)].int() <= 0i32) {
                        self.cur_lang = 0i32;
                    } else {
                        if (__av_eqtb[crate::ix::U(((7892314i32) - 1) as usize)].int() > biggest_lang) {
                            self.cur_lang = 0i32;
                        } else {
                            self.cur_lang = __av_eqtb[crate::ix::U(((7892314i32) - 1) as usize)].int();
                        }
                    }
                    self.scan_left_brace();
                    // §1015
                    k = 0i32;
                    self.hyf[crate::ix::U((0i32) as usize)] = 0i32;
                    digit_sensed = false;
                    while true {
                        {
                            self.get_x_token();
                            match self.cur_cmd {
                                letter | other_char => {
                                    // §1016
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
                                                                    self.print_nl(65544i32);
                                                                }
                                                                self.print(66393i32);
                                                            }
                                                            {
                                                                self.help_ptr = 1i32;
                                                                self.help_line[crate::ix::U((0i32) as usize)] = 66392i32;
                                                            }
                                                            self.error();
                                                        }
                                                    }
                                                }
                                            }
                                            if (self.cur_chr > self.max_hyph_char) {
                                                self.max_hyph_char = self.cur_chr;
                                            }
                                            if (k < self.max_hyphenatable_length()) {
                                                {
                                                    k = (k).wrapping_add(1i32);
                                                    { let __v1156 = self.cur_chr; self.hc[crate::ix::U((k) as usize)] = __v1156; }
                                                    self.hyf[crate::ix::U((k) as usize)] = 0i32;
                                                    digit_sensed = false;
                                                }
                                            }
                                        }
                                    } else {
                                        if (k < self.max_hyphenatable_length()) {
                                            {
                                                { let __v1157 = (self.cur_chr).wrapping_sub(48i32); self.hyf[crate::ix::U((k) as usize)] = __v1157; }
                                                digit_sensed = true;
                                            }
                                        }
                                    }
                                }
                                spacer | right_brace => {
                                    // §1015
                                    {
                                        if (k > 0i32) {
                                            // §1017
                                            {
                                                'l_done1_f: {
                                                    // §1019
                                                    if ((*self.hc.at::<4099>(crate::ix::U((1i32) as usize))) == 0i32) {
                                                        self.hyf[crate::ix::U((0i32) as usize)] = 0i32;
                                                    }
                                                    if ((*self.hc.at::<4099>(crate::ix::U((k) as usize))) == 0i32) {
                                                        self.hyf[crate::ix::U((k) as usize)] = 0i32;
                                                    }
                                                    l = k;
                                                    v = min_quarterword;
                                                    while true {
                                                        {
                                                            if ((*self.hyf.at::<4097>(crate::ix::U((l) as usize))) != 0i32) {
                                                                v = self.new_trie_op((k).wrapping_sub(l), (*self.hyf.at::<4097>(crate::ix::U((l) as usize))), v);
                                                            }
                                                            if (l > 0i32) {
                                                                l = (l).wrapping_sub(1i32);
                                                            } else {
                                                                break 'l_done1_f;
                                                            }
                                                        }
                                                    }
                                                }
                                                // §1017
                                                q = 0i32;
                                                { let __v1158 = self.cur_lang; self.hc[crate::ix::U((0i32) as usize)] = __v1158; }
                                                while (l <= k) {
                                                    {
                                                        c = (*self.hc.at::<4099>(crate::ix::U((l) as usize)));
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
                                                            // §1018
                                                            {
                                                                if (self.trie_ptr == trie_size) {
                                                                    self.overflow(66387i32, trie_size);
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
                                                        // §1017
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
                                                                self.print_nl(65544i32);
                                                            }
                                                            self.print(66394i32);
                                                        }
                                                        {
                                                            self.help_ptr = 1i32;
                                                            self.help_line[crate::ix::U((0i32) as usize)] = 66392i32;
                                                        }
                                                        self.error();
                                                    }
                                                }
                                                self.trie_o[crate::ix::U((q) as usize)] = v;
                                            }
                                        }
                                        // §1015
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
                                                self.print_nl(65544i32);
                                            }
                                            self.print(66391i32);
                                        }
                                        self.print_esc(66389i32);
                                        {
                                            self.help_ptr = 1i32;
                                            self.help_line[crate::ix::U((0i32) as usize)] = 66392i32;
                                        }
                                        self.error();
                                    }
                                }
                            }
                        }
                    }
                }
                // §1014
                if (__av_eqtb[crate::ix::U(((7892333i32) - 1) as usize)].int() > 0i32) {
                    // §1666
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
                            // §1018
                            {
                                if (self.trie_ptr == trie_size) {
                                    self.overflow(66387i32, trie_size);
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
                        // §1666
                        q = p;
                        // §1667
                        p = (*self.trie_l.at::<1100001>(crate::ix::U((q) as usize)));
                        first_child = true;
                        {
                            let __for_end_6 = 255i32;
                            c = 0i32;
                            while c <= __for_end_6 {
                                if ((__av_eqtb[crate::ix::U((((lc_code_base).wrapping_add(c)) - 1) as usize)].hh_rh() > 0i32) || ((c == 255i32) && first_child)) {
                                    {
                                        if (p == 0i32) {
                                            // §1018
                                            {
                                                if (self.trie_ptr == trie_size) {
                                                    self.overflow(66387i32, trie_size);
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
                                            // §1667
                                            self.trie_c[crate::ix::U((p) as usize)] = c;
                                        }
                                        { let __v1159 = __av_eqtb[crate::ix::U((((lc_code_base).wrapping_add(c)) - 1) as usize)].hh_rh(); self.trie_o[crate::ix::U((p) as usize)] = __v1159; }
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
            // §1014
            {
                {
                    self.dg_mark();
                    if (self.interaction == error_stop_mode) {
                    }
                    if self.file_line_error_style_p {
                        self.print_file_line();
                    } else {
                        self.print_nl(65544i32);
                    }
                    self.print(66388i32);
                }
                self.print_esc(66389i32);
                {
                    self.help_ptr = 1i32;
                    self.help_line[crate::ix::U((0i32) as usize)] = 66390i32;
                }
                self.error();
                { let __v1160 = self.scan_toks(false, false); __av_mem[crate::ix::U((garbage) as usize)].set_hh_rh(__v1160); }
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
    // §1020
    pub fn init_trie(&mut self) {
        let mut p: trie_pointer = 0; // §1020
        let mut j: i32 = 0; // §1020
        let mut k: i32 = 0; // §1020
        let mut t: i32 = 0; // §1020
        let mut r: trie_pointer = 0; // §1020
        let mut s: trie_pointer = 0; // §1020
        let mut h: two_halves = two_halves::default(); // §1020
        self.max_hyph_char = (self.max_hyph_char).wrapping_add(1i32);
        // §999
        self.op_start[crate::ix::U((0i32) as usize)] = (0i32).wrapping_neg();
        {
            let __for_end_2 = biggest_lang;
            j = 1i32;
            while j <= __for_end_2 {
                { let __v1161 = ((*self.op_start.at::<256>(crate::ix::U(((j).wrapping_sub(1i32)) as usize)))).wrapping_add((*self.trie_used.at::<256>(crate::ix::U(((j).wrapping_sub(1i32)) as usize)))); self.op_start[crate::ix::U((j) as usize)] = __v1161; }
                j = j.wrapping_add(1);
            }
        }
        {
            let __for_end_2 = self.trie_op_ptr;
            j = 1i32;
            while j <= __for_end_2 {
                { let __v1162 = ((*self.op_start.at::<256>(crate::ix::U(((*self.trie_op_lang.at::<35111>(crate::ix::U(((j) - 1) as usize)))) as usize)))).wrapping_add((*self.trie_op_val.at::<35111>(crate::ix::U(((j) - 1) as usize)))); self.trie_op_hash[crate::ix::U(((j) + 35111) as usize)] = __v1162; }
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
                        { let __v1163 = (*self.hyf_distance.at::<35111>(crate::ix::U(((j) - 1) as usize))); self.hyf_distance[crate::ix::U(((k) - 1) as usize)] = __v1163; }
                        self.hyf_distance[crate::ix::U(((j) - 1) as usize)] = t;
                        t = (*self.hyf_num.at::<35111>(crate::ix::U(((k) - 1) as usize)));
                        { let __v1164 = (*self.hyf_num.at::<35111>(crate::ix::U(((j) - 1) as usize))); self.hyf_num[crate::ix::U(((k) - 1) as usize)] = __v1164; }
                        self.hyf_num[crate::ix::U(((j) - 1) as usize)] = t;
                        t = (*self.hyf_next.at::<35111>(crate::ix::U(((k) - 1) as usize)));
                        { let __v1165 = (*self.hyf_next.at::<35111>(crate::ix::U(((j) - 1) as usize))); self.hyf_next[crate::ix::U(((k) - 1) as usize)] = __v1165; }
                        self.hyf_next[crate::ix::U(((j) - 1) as usize)] = t;
                        { let __v1166 = (*self.trie_op_hash.at::<70223>(crate::ix::U(((k) + 35111) as usize))); self.trie_op_hash[crate::ix::U(((j) + 35111) as usize)] = __v1166; }
                        self.trie_op_hash[crate::ix::U(((k) + 35111) as usize)] = k;
                    }
                }
                j = j.wrapping_add(1);
            }
        }
        // §1006
        {
            let __for_end_2 = trie_size;
            p = 0i32;
            while p <= __for_end_2 {
                self.trie_hash[crate::ix::U((p) as usize)] = 0i32;
                p = p.wrapping_add(1);
            }
        }
        { let __v1167 = self.compress_trie((*self.trie_r.at::<1100001>(crate::ix::U((0i32) as usize)))); self.trie_r[crate::ix::U((0i32) as usize)] = __v1167; }
        { let __v1168 = self.compress_trie((*self.trie_l.at::<1100001>(crate::ix::U((0i32) as usize)))); self.trie_l[crate::ix::U((0i32) as usize)] = __v1168; }
        {
            let __for_end_2 = self.trie_ptr;
            p = 0i32;
            while p <= __for_end_2 {
                self.trie_hash[crate::ix::U((p) as usize)] = 0i32;
                p = p.wrapping_add(1);
            }
        }
        {
            let __for_end_2 = biggest_char;
            p = 0i32;
            while p <= __for_end_2 {
                self.trie_min[crate::ix::U((p) as usize)] = (p).wrapping_add(1i32);
                p = p.wrapping_add(1);
            }
        }
        self.trie[crate::ix::U((0i32) as usize)].set_rh(1i32);
        self.trie_max = 0i32;
        // §1020
        if ((*self.trie_l.at::<1100001>(crate::ix::U((0i32) as usize))) != 0i32) {
            {
                self.first_fit((*self.trie_l.at::<1100001>(crate::ix::U((0i32) as usize))));
                self.trie_pack((*self.trie_l.at::<1100001>(crate::ix::U((0i32) as usize))));
            }
        }
        if ((*self.trie_r.at::<1100001>(crate::ix::U((0i32) as usize))) != 0i32) {
            // §1668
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
        // §1012
        h.set_rh(0i32);
        h.set_b0(min_quarterword);
        h.set_b1(min_quarterword);
        if (self.trie_max == 0i32) {
            {
                {
                    let __for_end_4 = self.max_hyph_char;
                    r = 0i32;
                    while r <= __for_end_4 {
                        self.trie[crate::ix::U((r) as usize)] = h;
                        r = r.wrapping_add(1);
                    }
                }
                self.trie_max = self.max_hyph_char;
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
        // §1020
        self.trie_not_ready = false;
    }

    /// Since `line_break` is a rather lengthy procedure---sort of a small world unto
    /// itself---we must build it up little by little, somewhat more cautiously
    /// than we have done with the simpler procedures of \TeX. Here is the
    /// general outline.
    // §863
    pub fn line_break(&mut self, mut d: bool) {
        let mut auto_breaking: bool = false; // §910
        let mut prev_p: halfword = 0; // §910
        let mut q: halfword = 0; // §910
        let mut r: halfword = 0; // §910
        let mut s: halfword = 0; // §910
        let mut prev_s: halfword = 0; // §910
        let mut f: internal_font_number = 0; // §910
        let mut j: small_number = 0; // §942
        let mut c: UnicodeScalar = 0; // §942
        let mut l: i32 = 0; // §948
        let mut i: i32 = 0; // §948
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<9606998>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_done_f: {
            self.pack_begin_line = self.cur_list.ml_field;
            self.ls_pack_tag = (*self.ls_nest_tag.at::<1001>(crate::ix::U((self.nest_ptr) as usize)));
            // §864
            { let __v1169 = __av_mem[crate::ix::U((self.cur_list.head_field) as usize)].hh_rh(); __av_mem[crate::ix::U((temp_head) as usize)].set_hh_rh(__v1169); }
            if (self.cur_list.tail_field >= self.hi_mem_min) {
                {
                    { let __ix1170 = self.cur_list.tail_field; let __v1171 = self.new_penalty(inf_penalty); __av_mem[crate::ix::U((__ix1170) as usize)].set_hh_rh(__v1171); }
                    self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                }
            } else {
                if (__av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_b0() != glue_node) {
                    {
                        { let __ix1172 = self.cur_list.tail_field; let __v1173 = self.new_penalty(inf_penalty); __av_mem[crate::ix::U((__ix1172) as usize)].set_hh_rh(__v1173); }
                        self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                    }
                } else {
                    {
                        { let __ix1174 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1174) as usize)].set_hh_b0(penalty_node); }
                        self.delete_glue_ref(__av_mem[crate::ix::U(((self.cur_list.tail_field).wrapping_add(1i32)) as usize)].hh_lh());
                        self.flush_node_list(__av_mem[crate::ix::U(((self.cur_list.tail_field).wrapping_add(1i32)) as usize)].hh_rh());
                        { let __ix1175 = (self.cur_list.tail_field).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1175) as usize)].set_int(inf_penalty); }
                    }
                }
            }
            { let __ix1176 = self.cur_list.tail_field; let __v1177 = self.new_param_glue(par_fill_skip_code); __av_mem[crate::ix::U((__ix1176) as usize)].set_hh_rh(__v1177); }
            self.last_line_fill = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
            self.init_cur_lang = (self.cur_list.pg_field % 65536i32);
            self.init_l_hyf = (self.cur_list.pg_field / 4194304i32);
            self.init_r_hyf = ((self.cur_list.pg_field / 65536i32) % 64i32);
            self.pop_nest();
            // §875
            self.no_shrink_error_yet = true;
            if ((__av_mem[crate::ix::U((__av_eqtb[crate::ix::U(((1205771i32) - 1) as usize)].hh_rh()) as usize)].hh_b1() != normal) && (__av_mem[crate::ix::U(((__av_eqtb[crate::ix::U(((1205771i32) - 1) as usize)].hh_rh()).wrapping_add(3i32)) as usize)].int() != 0i32)) {
                {
                    { let __v1178 = self.finite_shrink(__av_eqtb[crate::ix::U(((1205771i32) - 1) as usize)].hh_rh()); __av_eqtb[crate::ix::U(((1205771i32) - 1) as usize)].set_hh_rh(__v1178); }
                }
            }
            if ((__av_mem[crate::ix::U((__av_eqtb[crate::ix::U(((1205772i32) - 1) as usize)].hh_rh()) as usize)].hh_b1() != normal) && (__av_mem[crate::ix::U(((__av_eqtb[crate::ix::U(((1205772i32) - 1) as usize)].hh_rh()).wrapping_add(3i32)) as usize)].int() != 0i32)) {
                {
                    { let __v1179 = self.finite_shrink(__av_eqtb[crate::ix::U(((1205772i32) - 1) as usize)].hh_rh()); __av_eqtb[crate::ix::U(((1205772i32) - 1) as usize)].set_hh_rh(__v1179); }
                }
            }
            q = __av_eqtb[crate::ix::U(((1205771i32) - 1) as usize)].hh_rh();
            r = __av_eqtb[crate::ix::U(((1205772i32) - 1) as usize)].hh_rh();
            { let __v1180 = (__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int()).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].int()); self.background[crate::ix::U(((1i32) - 1) as usize)] = __v1180; }
            self.background[crate::ix::U(((2i32) - 1) as usize)] = 0i32;
            self.background[crate::ix::U(((3i32) - 1) as usize)] = 0i32;
            self.background[crate::ix::U(((4i32) - 1) as usize)] = 0i32;
            self.background[crate::ix::U(((5i32) - 1) as usize)] = 0i32;
            { let __ix1181 = (2i32).wrapping_add(__av_mem[crate::ix::U((q) as usize)].hh_b0()); let __v1182 = __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].int(); self.background[crate::ix::U(((__ix1181) - 1) as usize)] = __v1182; }
            { let __ix1183 = (2i32).wrapping_add(__av_mem[crate::ix::U((r) as usize)].hh_b0()); let __v1184 = ((*self.background.at::<6>(crate::ix::U((((2i32).wrapping_add(__av_mem[crate::ix::U((r) as usize)].hh_b0())) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].int()); self.background[crate::ix::U(((__ix1183) - 1) as usize)] = __v1184; }
            { let __v1185 = (__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int()).wrapping_add(__av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int()); self.background[crate::ix::U(((6i32) - 1) as usize)] = __v1185; }
            // §1654
            self.do_last_line_fit = false;
            self.active_node_size = active_node_size_normal;
            if (__av_eqtb[crate::ix::U(((7892331i32) - 1) as usize)].int() > 0i32) {
                {
                    q = __av_mem[crate::ix::U(((self.last_line_fill).wrapping_add(1i32)) as usize)].hh_lh();
                    if ((__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].int() > 0i32) && (__av_mem[crate::ix::U((q) as usize)].hh_b0() > normal)) {
                        if ((((*self.background.at::<6>(crate::ix::U(((3i32) - 1) as usize))) == 0i32) && ((*self.background.at::<6>(crate::ix::U(((4i32) - 1) as usize))) == 0i32)) && ((*self.background.at::<6>(crate::ix::U(((5i32) - 1) as usize))) == 0i32)) {
                            {
                                self.do_last_line_fit = true;
                                self.active_node_size = active_node_size_extended;
                                self.fill_width[crate::ix::U((0i32) as usize)] = 0i32;
                                self.fill_width[crate::ix::U((1i32) as usize)] = 0i32;
                                self.fill_width[crate::ix::U((2i32) as usize)] = 0i32;
                                { let __ix1186 = (__av_mem[crate::ix::U((q) as usize)].hh_b0()).wrapping_sub(1i32); let __v1187 = __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].int(); self.fill_width[crate::ix::U((__ix1186) as usize)] = __v1187; }
                            }
                        }
                    }
                }
            }
            // §882
            self.minimum_demerits = awful_bad;
            self.minimal_demerits[crate::ix::U((tight_fit) as usize)] = awful_bad;
            self.minimal_demerits[crate::ix::U((decent_fit) as usize)] = awful_bad;
            self.minimal_demerits[crate::ix::U((loose_fit) as usize)] = awful_bad;
            self.minimal_demerits[crate::ix::U((very_loose_fit) as usize)] = awful_bad;
            // §896
            if (__av_eqtb[crate::ix::U(((par_shape_loc) - 1) as usize)].hh_rh() == (268435455i32).wrapping_neg()) {
                if (__av_eqtb[crate::ix::U(((9006737i32) - 1) as usize)].int() == 0i32) {
                    {
                        self.last_special_line = 0i32;
                        self.second_width = __av_eqtb[crate::ix::U(((9006723i32) - 1) as usize)].int();
                        self.second_indent = 0i32;
                    }
                } else {
                    // §897
                    {
                        self.last_special_line = (__av_eqtb[crate::ix::U(((7892305i32) - 1) as usize)].int()).wrapping_abs();
                        if (__av_eqtb[crate::ix::U(((7892305i32) - 1) as usize)].int() < 0i32) {
                            {
                                self.first_width = (__av_eqtb[crate::ix::U(((9006723i32) - 1) as usize)].int()).wrapping_sub((__av_eqtb[crate::ix::U(((9006737i32) - 1) as usize)].int()).wrapping_abs());
                                if (__av_eqtb[crate::ix::U(((9006737i32) - 1) as usize)].int() >= 0i32) {
                                    self.first_indent = __av_eqtb[crate::ix::U(((9006737i32) - 1) as usize)].int();
                                } else {
                                    self.first_indent = 0i32;
                                }
                                self.second_width = __av_eqtb[crate::ix::U(((9006723i32) - 1) as usize)].int();
                                self.second_indent = 0i32;
                            }
                        } else {
                            {
                                self.first_width = __av_eqtb[crate::ix::U(((9006723i32) - 1) as usize)].int();
                                self.first_indent = 0i32;
                                self.second_width = (__av_eqtb[crate::ix::U(((9006723i32) - 1) as usize)].int()).wrapping_sub((__av_eqtb[crate::ix::U(((9006737i32) - 1) as usize)].int()).wrapping_abs());
                                if (__av_eqtb[crate::ix::U(((9006737i32) - 1) as usize)].int() >= 0i32) {
                                    self.second_indent = __av_eqtb[crate::ix::U(((9006737i32) - 1) as usize)].int();
                                } else {
                                    self.second_indent = 0i32;
                                }
                            }
                        }
                    }
                }
            } else {
                // §896
                {
                    self.last_special_line = (__av_mem[crate::ix::U((__av_eqtb[crate::ix::U(((par_shape_loc) - 1) as usize)].hh_rh()) as usize)].hh_lh()).wrapping_sub(1i32);
                    self.second_width = __av_mem[crate::ix::U(((__av_eqtb[crate::ix::U(((par_shape_loc) - 1) as usize)].hh_rh()).wrapping_add((2i32).wrapping_mul((self.last_special_line).wrapping_add(1i32)))) as usize)].int();
                    self.second_indent = __av_mem[crate::ix::U((((__av_eqtb[crate::ix::U(((par_shape_loc) - 1) as usize)].hh_rh()).wrapping_add((2i32).wrapping_mul(self.last_special_line))).wrapping_add(1i32)) as usize)].int();
                }
            }
            if (__av_eqtb[crate::ix::U(((7892283i32) - 1) as usize)].int() == 0i32) {
                self.easy_line = self.last_special_line;
            } else {
                self.easy_line = max_halfword;
            }
            // §911
            self.threshold = __av_eqtb[crate::ix::U(((7892264i32) - 1) as usize)].int();
            if (self.threshold >= 0i32) {
                {
                    if (__av_eqtb[crate::ix::U(((7892296i32) - 1) as usize)].int() > 0i32) {
                        {
                            self.begin_diagnostic();
                            self.print_nl(66367i32);
                        }
                    }
                    self.second_pass = false;
                    self.final_pass = false;
                }
            } else {
                {
                    self.threshold = __av_eqtb[crate::ix::U(((7892265i32) - 1) as usize)].int();
                    self.second_pass = true;
                    self.final_pass = (__av_eqtb[crate::ix::U(((9006740i32) - 1) as usize)].int() <= 0i32);
                    if (__av_eqtb[crate::ix::U(((7892296i32) - 1) as usize)].int() > 0i32) {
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
                        // §939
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
                    // §912
                    q = self.get_node(self.active_node_size);
                    __av_mem[crate::ix::U((q) as usize)].set_hh_b0(unhyphenated);
                    __av_mem[crate::ix::U((q) as usize)].set_hh_b1(decent_fit);
                    __av_mem[crate::ix::U((q) as usize)].set_hh_rh(last_active);
                    __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_rh((268435455i32).wrapping_neg());
                    { let __v1188 = (self.cur_list.pg_field).wrapping_add(1i32); __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_lh(__v1188); }
                    __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].set_int(0i32);
                    __av_mem[crate::ix::U((active) as usize)].set_hh_rh(q);
                    if self.do_last_line_fit {
                        // §1656
                        {
                            __av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].set_int(0i32);
                            __av_mem[crate::ix::U(((q).wrapping_add(4i32)) as usize)].set_int(0i32);
                        }
                    }
                    // §912
                    { let __v1189 = (*self.background.at::<6>(crate::ix::U(((1i32) - 1) as usize))); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1189; }
                    { let __v1190 = (*self.background.at::<6>(crate::ix::U(((2i32) - 1) as usize))); self.active_width[crate::ix::U(((2i32) - 1) as usize)] = __v1190; }
                    { let __v1191 = (*self.background.at::<6>(crate::ix::U(((3i32) - 1) as usize))); self.active_width[crate::ix::U(((3i32) - 1) as usize)] = __v1191; }
                    { let __v1192 = (*self.background.at::<6>(crate::ix::U(((4i32) - 1) as usize))); self.active_width[crate::ix::U(((4i32) - 1) as usize)] = __v1192; }
                    { let __v1193 = (*self.background.at::<6>(crate::ix::U(((5i32) - 1) as usize))); self.active_width[crate::ix::U(((5i32) - 1) as usize)] = __v1193; }
                    { let __v1194 = (*self.background.at::<6>(crate::ix::U(((6i32) - 1) as usize))); self.active_width[crate::ix::U(((6i32) - 1) as usize)] = __v1194; }
                    self.passive = (268435455i32).wrapping_neg();
                    self.printed_node = temp_head;
                    self.pass_number = 0i32;
                    self.font_in_short_display = null_font;
                    // §911
                    self.cur_p = __av_mem[crate::ix::U((temp_head) as usize)].hh_rh();
                    auto_breaking = true;
                    {
                        prev_p = self.cur_p;
                        self.global_prev_p = self.cur_p;
                    }
                    self.first_p = self.cur_p;
                    while ((self.cur_p != (268435455i32).wrapping_neg()) && (__av_mem[crate::ix::U((active) as usize)].hh_rh() != last_active)) {
                        // §914
                        {
                            'l_done5_f: {
                                if (self.cur_p >= self.hi_mem_min) {
                                    // §915
                                    {
                                        {
                                            prev_p = self.cur_p;
                                            self.global_prev_p = self.cur_p;
                                        }
                                        loop {
                                            f = __av_mem[crate::ix::U((self.cur_p) as usize)].hh_b0();
                                            { let __v1195 = ((*self.active_width.at::<6>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add({ let __s1198 = (((*self.width_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add({ let __s1197 = ({ let __a1196_0 = ((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(self.effective_char(true, f, __av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1())); self.char_info_loc(__a1196_0) }) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1197))) }.qqqq_b0())) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1198))) }.int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1195; }
                                            self.cur_p = __av_mem[crate::ix::U((self.cur_p) as usize)].hh_rh();
                                            if (!(self.cur_p >= self.hi_mem_min)) { break; }
                                        }
                                    }
                                }
                                // §914
                                match __av_mem[crate::ix::U((self.cur_p) as usize)].hh_b0() {
                                    hlist_node | vlist_node | rule_node => {
                                        { let __v1199 = ((*self.active_width.at::<6>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1199; }
                                    }
                                    whatsit_node => {
                                        // §1422
                                        if (__av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1() == language_node) {
                                            {
                                                self.cur_lang = __av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_rh();
                                                self.l_hyf = __av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_b0();
                                                self.r_hyf = __av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_b1();
                                                if ((*self.trie.at::<1100001>(crate::ix::U(((self.hyph_start).wrapping_add(self.cur_lang)) as usize))).b1() != self.cur_lang) {
                                                    self.hyph_index = 0i32;
                                                } else {
                                                    self.hyph_index = (*self.trie.at::<1100001>(crate::ix::U(((self.hyph_start).wrapping_add(self.cur_lang)) as usize))).rh();
                                                }
                                            }
                                        } else {
                                            if (((((__av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1() >= native_word_node) && (__av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1() <= native_word_node_AT)) || (__av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1() == glyph_node)) || (__av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1() == pic_node)) || (__av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1() == pdf_node)) {
                                                {
                                                    { let __v1200 = ((*self.active_width.at::<6>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1200; }
                                                }
                                            }
                                        }
                                    }
                                    glue_node => {
                                        // §914
                                        {
                                            // §916
                                            if auto_breaking {
                                                {
                                                    if (prev_p >= self.hi_mem_min) {
                                                        self.try_break(0i32, unhyphenated);
                                                    } else {
                                                        if (__av_mem[crate::ix::U((prev_p) as usize)].hh_b0() < math_node) {
                                                            self.try_break(0i32, unhyphenated);
                                                        } else {
                                                            if ((__av_mem[crate::ix::U((prev_p) as usize)].hh_b0() == kern_node) && (__av_mem[crate::ix::U((prev_p) as usize)].hh_b1() != explicit)) {
                                                                self.try_break(0i32, unhyphenated);
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                            if ((__av_mem[crate::ix::U((__av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_lh()) as usize)].hh_b1() != normal) && (__av_mem[crate::ix::U(((__av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_lh()).wrapping_add(3i32)) as usize)].int() != 0i32)) {
                                                {
                                                    { let __ix1201 = (self.cur_p).wrapping_add(1i32); let __v1202 = self.finite_shrink(__av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_lh()); __av_mem[crate::ix::U((__ix1201) as usize)].set_hh_lh(__v1202); }
                                                }
                                            }
                                            q = __av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_lh();
                                            { let __v1203 = ((*self.active_width.at::<6>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1203; }
                                            { let __ix1204 = (2i32).wrapping_add(__av_mem[crate::ix::U((q) as usize)].hh_b0()); let __v1205 = ((*self.active_width.at::<6>(crate::ix::U((((2i32).wrapping_add(__av_mem[crate::ix::U((q) as usize)].hh_b0())) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].int()); self.active_width[crate::ix::U(((__ix1204) - 1) as usize)] = __v1205; }
                                            { let __v1206 = ((*self.active_width.at::<6>(crate::ix::U(((6i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int()); self.active_width[crate::ix::U(((6i32) - 1) as usize)] = __v1206; }
                                            // §914
                                            if (self.second_pass && auto_breaking) {
                                                // §943
                                                {
                                                    'l_done1_f: {
                                                        prev_s = self.cur_p;
                                                        s = __av_mem[crate::ix::U((prev_s) as usize)].hh_rh();
                                                        if (s != (268435455i32).wrapping_neg()) {
                                                            {
                                                                'l_done4_f: {
                                                                    'l_done2_f: {
                                                                        // §949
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
                                                                                            if (__av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_rh() == (268435455i32).wrapping_neg()) {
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
                                                                                                            if ((__av_mem[crate::ix::U((s) as usize)].hh_b1() >= native_word_node) && (__av_mem[crate::ix::U((s) as usize)].hh_b1() <= native_word_node_AT)) {
                                                                                                                {
                                                                                                                    {
                                                                                                                        let __for_end_29 = (__av_mem[crate::ix::U(((s).wrapping_add(4i32)) as usize)].qqqq_b2()).wrapping_sub(1i32);
                                                                                                                        l = 0i32;
                                                                                                                        while l <= __for_end_29 {
                                                                                                                            {
                                                                                                                                c = self.get_native_usv(s, l);
                                                                                                                                if (__av_eqtb[crate::ix::U((((lc_code_base).wrapping_add(c)) - 1) as usize)].hh_rh() != 0i32) {
                                                                                                                                    {
                                                                                                                                        self.hf = __av_mem[crate::ix::U(((s).wrapping_add(4i32)) as usize)].qqqq_b1();
                                                                                                                                        prev_s = s;
                                                                                                                                        if ((__av_eqtb[crate::ix::U((((lc_code_base).wrapping_add(c)) - 1) as usize)].hh_rh() == c) || (__av_eqtb[crate::ix::U(((7892302i32) - 1) as usize)].int() > 0i32)) {
                                                                                                                                            break 'l_done2_f;
                                                                                                                                        } else {
                                                                                                                                            break 'l_done1_f;
                                                                                                                                        }
                                                                                                                                    }
                                                                                                                                }
                                                                                                                                if (c >= 65536i32) {
                                                                                                                                    l = (l).wrapping_add(1i32);
                                                                                                                                }
                                                                                                                            }
                                                                                                                            l = l.wrapping_add(1);
                                                                                                                        }
                                                                                                                    }
                                                                                                                }
                                                                                                            }
                                                                                                            // §1423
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
                                                                                                            // §949
                                                                                                            break 'l_continue_f;
                                                                                                        }
                                                                                                    } else {
                                                                                                        break 'l_done1_f;
                                                                                                    }
                                                                                                }
                                                                                            }
                                                                                        }
                                                                                    }
                                                                                    if ((self.hyph_index == 0i32) || (c > 255i32)) {
                                                                                        { let __v1207 = __av_eqtb[crate::ix::U((((lc_code_base).wrapping_add(c)) - 1) as usize)].hh_rh(); self.hc[crate::ix::U((0i32) as usize)] = __v1207; }
                                                                                    } else {
                                                                                        if ((*self.trie.at::<1100001>(crate::ix::U(((self.hyph_index).wrapping_add(c)) as usize))).b1() != c) {
                                                                                            self.hc[crate::ix::U((0i32) as usize)] = 0i32;
                                                                                        } else {
                                                                                            { let __v1208 = (*self.trie.at::<1100001>(crate::ix::U(((self.hyph_index).wrapping_add(c)) as usize))).b0(); self.hc[crate::ix::U((0i32) as usize)] = __v1208; }
                                                                                        }
                                                                                    }
                                                                                    if ((*self.hc.at::<4099>(crate::ix::U((0i32) as usize))) != 0i32) {
                                                                                        if (((*self.hc.at::<4099>(crate::ix::U((0i32) as usize))) == c) || (__av_eqtb[crate::ix::U(((7892302i32) - 1) as usize)].int() > 0i32)) {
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
                                                                    if (self.hyf_char > biggest_char) {
                                                                        break 'l_done1_f;
                                                                    }
                                                                    self.ha = prev_s;
                                                                    // §943
                                                                    if ((self.l_hyf).wrapping_add(self.r_hyf) > self.max_hyphenatable_length()) {
                                                                        break 'l_done1_f;
                                                                    }
                                                                    self.dl_hyph_begin(self.ha);
                                                                    if ((((self.ha != (268435455i32).wrapping_neg()) && (!(self.ha >= self.hi_mem_min))) && (__av_mem[crate::ix::U((self.ha) as usize)].hh_b0() == whatsit_node)) && ((__av_mem[crate::ix::U((self.ha) as usize)].hh_b1() >= native_word_node) && (__av_mem[crate::ix::U((self.ha) as usize)].hh_b1() <= native_word_node_AT))) {
                                                                        {
                                                                            // goto labels: done6, restart, L37
                                                                            let mut __goto_1: i32 = 0;
                                                                            'l_dispatch_1: loop {
                                                                                if __goto_1 <= 0 {
                                                                                    // §945
                                                                                    s = __av_mem[crate::ix::U((self.ha) as usize)].hh_rh();
                                                                                    while true {
                                                                                        {
                                                                                            if (!(s >= self.hi_mem_min)) {
                                                                                                match __av_mem[crate::ix::U((s) as usize)].hh_b0() {
                                                                                                    ligature_node => {
                                                                                                    }
                                                                                                    kern_node => {
                                                                                                        if (__av_mem[crate::ix::U((s) as usize)].hh_b1() != normal) {
                                                                                                            { __goto_1 = 1; continue 'l_dispatch_1; }
                                                                                                        }
                                                                                                    }
                                                                                                    whatsit_node | glue_node | penalty_node | ins_node | adjust_node | mark_node => {
                                                                                                        { __goto_1 = 1; continue 'l_dispatch_1; }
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
                                                                                if __goto_1 <= 1 { // done6
                                                                                    // §946
                                                                                    self.hn = 0i32;
                                                                                }
                                                                                if __goto_1 <= 2 { // restart
                                                                                    {
                                                                                        let __for_end_21 = (__av_mem[crate::ix::U(((self.ha).wrapping_add(4i32)) as usize)].qqqq_b2()).wrapping_sub(1i32);
                                                                                        l = 0i32;
                                                                                        while l <= __for_end_21 {
                                                                                            {
                                                                                                c = self.get_native_usv(self.ha, l);
                                                                                                if ((self.hyph_index == 0i32) || (c > 255i32)) {
                                                                                                    { let __v1209 = __av_eqtb[crate::ix::U((((lc_code_base).wrapping_add(c)) - 1) as usize)].hh_rh(); self.hc[crate::ix::U((0i32) as usize)] = __v1209; }
                                                                                                } else {
                                                                                                    if ((*self.trie.at::<1100001>(crate::ix::U(((self.hyph_index).wrapping_add(c)) as usize))).b1() != c) {
                                                                                                        self.hc[crate::ix::U((0i32) as usize)] = 0i32;
                                                                                                    } else {
                                                                                                        { let __v1210 = (*self.trie.at::<1100001>(crate::ix::U(((self.hyph_index).wrapping_add(c)) as usize))).b0(); self.hc[crate::ix::U((0i32) as usize)] = __v1210; }
                                                                                                    }
                                                                                                }
                                                                                                if ((*self.hc.at::<4099>(crate::ix::U((0i32) as usize))) == 0i32) {
                                                                                                    {
                                                                                                        if (self.hn > 0i32) {
                                                                                                            {
                                                                                                                // §947
                                                                                                                q = self.new_native_word_node(self.hf, (__av_mem[crate::ix::U(((self.ha).wrapping_add(4i32)) as usize)].qqqq_b2()).wrapping_sub(l));
                                                                                                                { let __v1211 = __av_mem[crate::ix::U((self.ha) as usize)].hh_b1(); __av_mem[crate::ix::U((q) as usize)].set_hh_b1(__v1211); }
                                                                                                                {
                                                                                                                    let __for_end_28 = (__av_mem[crate::ix::U(((self.ha).wrapping_add(4i32)) as usize)].qqqq_b2()).wrapping_sub(1i32);
                                                                                                                    i = l;
                                                                                                                    while i <= __for_end_28 {
                                                                                                                        { let __a1212_0 = q; let __a1212_1 = (i).wrapping_sub(l); let __a1212_2 = self.get_native_char(self.ha, i); self.set_native_char(__a1212_0, __a1212_1, __a1212_2) };
                                                                                                                        i = i.wrapping_add(1);
                                                                                                                    }
                                                                                                                }
                                                                                                                self.set_native_metrics(q, (__av_eqtb[crate::ix::U(((7892342i32) - 1) as usize)].int() > 0i32));
                                                                                                                { let __v1213 = __av_mem[crate::ix::U((self.ha) as usize)].hh_rh(); __av_mem[crate::ix::U((q) as usize)].set_hh_rh(__v1213); }
                                                                                                                { let __ix1214 = self.ha; __av_mem[crate::ix::U((__ix1214) as usize)].set_hh_rh(q); }
                                                                                                                { let __ix1215 = (self.ha).wrapping_add(4i32); __av_mem[crate::ix::U((__ix1215) as usize)].set_qqqq_b2(l); }
                                                                                                                self.set_native_metrics(self.ha, (__av_eqtb[crate::ix::U(((7892342i32) - 1) as usize)].int() > 0i32));
                                                                                                                // §946
                                                                                                                { __goto_1 = 3; continue 'l_dispatch_1; }
                                                                                                            }
                                                                                                        }
                                                                                                    }
                                                                                                } else {
                                                                                                    if ((self.hn == 0i32) && (l > 0i32)) {
                                                                                                        {
                                                                                                            // §947
                                                                                                            q = self.new_native_word_node(self.hf, (__av_mem[crate::ix::U(((self.ha).wrapping_add(4i32)) as usize)].qqqq_b2()).wrapping_sub(l));
                                                                                                            { let __v1216 = __av_mem[crate::ix::U((self.ha) as usize)].hh_b1(); __av_mem[crate::ix::U((q) as usize)].set_hh_b1(__v1216); }
                                                                                                            {
                                                                                                                let __for_end_27 = (__av_mem[crate::ix::U(((self.ha).wrapping_add(4i32)) as usize)].qqqq_b2()).wrapping_sub(1i32);
                                                                                                                i = l;
                                                                                                                while i <= __for_end_27 {
                                                                                                                    { let __a1217_0 = q; let __a1217_1 = (i).wrapping_sub(l); let __a1217_2 = self.get_native_char(self.ha, i); self.set_native_char(__a1217_0, __a1217_1, __a1217_2) };
                                                                                                                    i = i.wrapping_add(1);
                                                                                                                }
                                                                                                            }
                                                                                                            self.set_native_metrics(q, (__av_eqtb[crate::ix::U(((7892342i32) - 1) as usize)].int() > 0i32));
                                                                                                            { let __v1218 = __av_mem[crate::ix::U((self.ha) as usize)].hh_rh(); __av_mem[crate::ix::U((q) as usize)].set_hh_rh(__v1218); }
                                                                                                            { let __ix1219 = self.ha; __av_mem[crate::ix::U((__ix1219) as usize)].set_hh_rh(q); }
                                                                                                            { let __ix1220 = (self.ha).wrapping_add(4i32); __av_mem[crate::ix::U((__ix1220) as usize)].set_qqqq_b2(l); }
                                                                                                            self.set_native_metrics(self.ha, (__av_eqtb[crate::ix::U(((7892342i32) - 1) as usize)].int() > 0i32));
                                                                                                            // §946
                                                                                                            self.ha = __av_mem[crate::ix::U((self.ha) as usize)].hh_rh();
                                                                                                            { __goto_1 = 2; continue 'l_dispatch_1; }
                                                                                                        }
                                                                                                    } else {
                                                                                                        if (self.hn == self.max_hyphenatable_length()) {
                                                                                                            { __goto_1 = 3; continue 'l_dispatch_1; }
                                                                                                        } else {
                                                                                                            {
                                                                                                                self.hn = (self.hn).wrapping_add(1i32);
                                                                                                                if (c < 65536i32) {
                                                                                                                    {
                                                                                                                        self.hu[crate::ix::U((self.hn) as usize)] = c;
                                                                                                                        { let __ix1221 = self.hn; let __v1222 = (*self.hc.at::<4099>(crate::ix::U((0i32) as usize))); self.hc[crate::ix::U((__ix1221) as usize)] = __v1222; }
                                                                                                                    }
                                                                                                                } else {
                                                                                                                    {
                                                                                                                        self.hu[crate::ix::U((self.hn) as usize)] = (((c).wrapping_sub(65536i32) / 1024i32)).wrapping_add(55296i32);
                                                                                                                        { let __ix1223 = self.hn; let __v1224 = ((((*self.hc.at::<4099>(crate::ix::U((0i32) as usize)))).wrapping_sub(65536i32) / 1024i32)).wrapping_add(55296i32); self.hc[crate::ix::U((__ix1223) as usize)] = __v1224; }
                                                                                                                        self.hn = (self.hn).wrapping_add(1i32);
                                                                                                                        self.hu[crate::ix::U((self.hn) as usize)] = ((c % 1024i32)).wrapping_add(56320i32);
                                                                                                                        { let __ix1225 = self.hn; let __v1226 = (((*self.hc.at::<4099>(crate::ix::U((0i32) as usize))) % 1024i32)).wrapping_add(56320i32); self.hc[crate::ix::U((__ix1225) as usize)] = __v1226; }
                                                                                                                        l = (l).wrapping_add(1i32);
                                                                                                                    }
                                                                                                                }
                                                                                                                self.hyf_bchar = non_char;
                                                                                                            }
                                                                                                        }
                                                                                                    }
                                                                                                }
                                                                                            }
                                                                                            l = l.wrapping_add(1);
                                                                                        }
                                                                                    }
                                                                                }
                                                                                if __goto_1 <= 3 { // L37
                                                                                }
                                                                                break 'l_dispatch_1;
                                                                            }
                                                                        }
                                                                    } else {
                                                                        // §943
                                                                        {
                                                                            'l_done3_f: {
                                                                                // §950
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
                                                                                                if ((self.hyph_index == 0i32) || (c > 255i32)) {
                                                                                                    { let __v1227 = __av_eqtb[crate::ix::U((((lc_code_base).wrapping_add(c)) - 1) as usize)].hh_rh(); self.hc[crate::ix::U((0i32) as usize)] = __v1227; }
                                                                                                } else {
                                                                                                    if ((*self.trie.at::<1100001>(crate::ix::U(((self.hyph_index).wrapping_add(c)) as usize))).b1() != c) {
                                                                                                        self.hc[crate::ix::U((0i32) as usize)] = 0i32;
                                                                                                    } else {
                                                                                                        { let __v1228 = (*self.trie.at::<1100001>(crate::ix::U(((self.hyph_index).wrapping_add(c)) as usize))).b0(); self.hc[crate::ix::U((0i32) as usize)] = __v1228; }
                                                                                                    }
                                                                                                }
                                                                                                if ((*self.hc.at::<4099>(crate::ix::U((0i32) as usize))) == 0i32) {
                                                                                                    break 'l_done3_f;
                                                                                                }
                                                                                                if ((*self.hc.at::<4099>(crate::ix::U((0i32) as usize))) > self.max_hyph_char) {
                                                                                                    break 'l_done3_f;
                                                                                                }
                                                                                                if (self.hn == self.max_hyphenatable_length()) {
                                                                                                    break 'l_done3_f;
                                                                                                }
                                                                                                self.hb = s;
                                                                                                self.hn = (self.hn).wrapping_add(1i32);
                                                                                                self.hu[crate::ix::U((self.hn) as usize)] = c;
                                                                                                { let __ix1229 = self.hn; let __v1230 = (*self.hc.at::<4099>(crate::ix::U((0i32) as usize))); self.hc[crate::ix::U((__ix1229) as usize)] = __v1230; }
                                                                                                self.hyf_bchar = non_char;
                                                                                            }
                                                                                        } else {
                                                                                            if (__av_mem[crate::ix::U((s) as usize)].hh_b0() == ligature_node) {
                                                                                                // §951
                                                                                                {
                                                                                                    if (__av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_b0() != self.hf) {
                                                                                                        break 'l_done3_f;
                                                                                                    }
                                                                                                    j = self.hn;
                                                                                                    q = __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_rh();
                                                                                                    if (q > (268435455i32).wrapping_neg()) {
                                                                                                        self.hyf_bchar = __av_mem[crate::ix::U((q) as usize)].hh_b1();
                                                                                                    }
                                                                                                    while (q > (268435455i32).wrapping_neg()) {
                                                                                                        {
                                                                                                            c = __av_mem[crate::ix::U((q) as usize)].hh_b1();
                                                                                                            if ((self.hyph_index == 0i32) || (c > 255i32)) {
                                                                                                                { let __v1231 = __av_eqtb[crate::ix::U((((lc_code_base).wrapping_add(c)) - 1) as usize)].hh_rh(); self.hc[crate::ix::U((0i32) as usize)] = __v1231; }
                                                                                                            } else {
                                                                                                                if ((*self.trie.at::<1100001>(crate::ix::U(((self.hyph_index).wrapping_add(c)) as usize))).b1() != c) {
                                                                                                                    self.hc[crate::ix::U((0i32) as usize)] = 0i32;
                                                                                                                } else {
                                                                                                                    { let __v1232 = (*self.trie.at::<1100001>(crate::ix::U(((self.hyph_index).wrapping_add(c)) as usize))).b0(); self.hc[crate::ix::U((0i32) as usize)] = __v1232; }
                                                                                                                }
                                                                                                            }
                                                                                                            if ((*self.hc.at::<4099>(crate::ix::U((0i32) as usize))) == 0i32) {
                                                                                                                break 'l_done3_f;
                                                                                                            }
                                                                                                            if ((*self.hc.at::<4099>(crate::ix::U((0i32) as usize))) > self.max_hyph_char) {
                                                                                                                break 'l_done3_f;
                                                                                                            }
                                                                                                            if (j == self.max_hyphenatable_length()) {
                                                                                                                break 'l_done3_f;
                                                                                                            }
                                                                                                            j = (j).wrapping_add(1i32);
                                                                                                            self.hu[crate::ix::U((j) as usize)] = c;
                                                                                                            { let __v1233 = (*self.hc.at::<4099>(crate::ix::U((0i32) as usize))); self.hc[crate::ix::U((j) as usize)] = __v1233; }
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
                                                                                                // §950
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
                                                                        }
                                                                    }
                                                                    // §952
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
                                                                // §943
                                                                self.hyphenate();
                                                            }
                                                        }
                                                    }
                                                    self.dl_hyph_end();
                                                }
                                            }
                                        }
                                    }
                                    kern_node => {
                                        // §914
                                        if (__av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1() == explicit) {
                                            {
                                                if ((!(__av_mem[crate::ix::U((self.cur_p) as usize)].hh_rh() >= self.hi_mem_min)) && auto_breaking) {
                                                    if (__av_mem[crate::ix::U((__av_mem[crate::ix::U((self.cur_p) as usize)].hh_rh()) as usize)].hh_b0() == glue_node) {
                                                        self.try_break(0i32, unhyphenated);
                                                    }
                                                }
                                                { let __v1234 = ((*self.active_width.at::<6>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1234; }
                                            }
                                        } else {
                                            { let __v1235 = ((*self.active_width.at::<6>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1235; }
                                        }
                                    }
                                    ligature_node => {
                                        {
                                            f = __av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_b0();
                                            self.xtx_ligature_present = true;
                                            { let __v1236 = ((*self.active_width.at::<6>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add({ let __s1239 = (((*self.width_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add({ let __s1238 = ({ let __a1237_0 = ((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(self.effective_char(true, f, __av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_b1())); self.char_info_loc(__a1237_0) }) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1238))) }.qqqq_b0())) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1239))) }.int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1236; }
                                        }
                                    }
                                    disc_node => {
                                        // §917
                                        {
                                            s = __av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].hh_lh();
                                            self.disc_width = 0i32;
                                            if (s == (268435455i32).wrapping_neg()) {
                                                self.try_break(__av_eqtb[crate::ix::U(((7892268i32) - 1) as usize)].int(), hyphenated);
                                            } else {
                                                {
                                                    loop {
                                                        // §918
                                                        if (s >= self.hi_mem_min) {
                                                            {
                                                                f = __av_mem[crate::ix::U((s) as usize)].hh_b0();
                                                                self.disc_width = (self.disc_width).wrapping_add({ let __s1242 = (((*self.width_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add({ let __s1241 = ({ let __a1240_0 = ((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(self.effective_char(true, f, __av_mem[crate::ix::U((s) as usize)].hh_b1())); self.char_info_loc(__a1240_0) }) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1241))) }.qqqq_b0())) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1242))) }.int());
                                                            }
                                                        } else {
                                                            match __av_mem[crate::ix::U((s) as usize)].hh_b0() {
                                                                ligature_node => {
                                                                    {
                                                                        f = __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_b0();
                                                                        self.xtx_ligature_present = true;
                                                                        self.disc_width = (self.disc_width).wrapping_add({ let __s1245 = (((*self.width_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add({ let __s1244 = ({ let __a1243_0 = ((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(self.effective_char(true, f, __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_b1())); self.char_info_loc(__a1243_0) }) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1244))) }.qqqq_b0())) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1245))) }.int());
                                                                    }
                                                                }
                                                                hlist_node | vlist_node | rule_node | kern_node => {
                                                                    self.disc_width = (self.disc_width).wrapping_add(__av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].int());
                                                                }
                                                                whatsit_node => {
                                                                    if (((((__av_mem[crate::ix::U((s) as usize)].hh_b1() >= native_word_node) && (__av_mem[crate::ix::U((s) as usize)].hh_b1() <= native_word_node_AT)) || (__av_mem[crate::ix::U((s) as usize)].hh_b1() == glyph_node)) || (__av_mem[crate::ix::U((s) as usize)].hh_b1() == pic_node)) || (__av_mem[crate::ix::U((s) as usize)].hh_b1() == pdf_node)) {
                                                                        self.disc_width = (self.disc_width).wrapping_add(__av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].int());
                                                                    } else {
                                                                        self.confusion(66371i32);
                                                                    }
                                                                }
                                                                _ => {
                                                                    self.confusion(66372i32);
                                                                }
                                                            }
                                                        }
                                                        // §917
                                                        s = __av_mem[crate::ix::U((s) as usize)].hh_rh();
                                                        if (s == (268435455i32).wrapping_neg()) { break; }
                                                    }
                                                    { let __v1246 = ((*self.active_width.at::<6>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(self.disc_width); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1246; }
                                                    self.try_break(__av_eqtb[crate::ix::U(((7892267i32) - 1) as usize)].int(), hyphenated);
                                                    { let __v1247 = ((*self.active_width.at::<6>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_sub(self.disc_width); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1247; }
                                                }
                                            }
                                            r = __av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1();
                                            s = __av_mem[crate::ix::U((self.cur_p) as usize)].hh_rh();
                                            while (r > 0i32) {
                                                {
                                                    // §919
                                                    if (s >= self.hi_mem_min) {
                                                        {
                                                            f = __av_mem[crate::ix::U((s) as usize)].hh_b0();
                                                            { let __v1248 = ((*self.active_width.at::<6>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add({ let __s1251 = (((*self.width_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add({ let __s1250 = ({ let __a1249_0 = ((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(self.effective_char(true, f, __av_mem[crate::ix::U((s) as usize)].hh_b1())); self.char_info_loc(__a1249_0) }) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1250))) }.qqqq_b0())) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1251))) }.int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1248; }
                                                        }
                                                    } else {
                                                        match __av_mem[crate::ix::U((s) as usize)].hh_b0() {
                                                            ligature_node => {
                                                                {
                                                                    f = __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_b0();
                                                                    self.xtx_ligature_present = true;
                                                                    { let __v1252 = ((*self.active_width.at::<6>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add({ let __s1255 = (((*self.width_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add({ let __s1254 = ({ let __a1253_0 = ((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(self.effective_char(true, f, __av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].hh_b1())); self.char_info_loc(__a1253_0) }) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1254))) }.qqqq_b0())) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1255))) }.int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1252; }
                                                                }
                                                            }
                                                            hlist_node | vlist_node | rule_node | kern_node => {
                                                                { let __v1256 = ((*self.active_width.at::<6>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1256; }
                                                            }
                                                            whatsit_node => {
                                                                if (((((__av_mem[crate::ix::U((s) as usize)].hh_b1() >= native_word_node) && (__av_mem[crate::ix::U((s) as usize)].hh_b1() <= native_word_node_AT)) || (__av_mem[crate::ix::U((s) as usize)].hh_b1() == glyph_node)) || (__av_mem[crate::ix::U((s) as usize)].hh_b1() == pic_node)) || (__av_mem[crate::ix::U((s) as usize)].hh_b1() == pdf_node)) {
                                                                    { let __v1257 = ((*self.active_width.at::<6>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((s).wrapping_add(1i32)) as usize)].int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1257; }
                                                                } else {
                                                                    self.confusion(66373i32);
                                                                }
                                                            }
                                                            _ => {
                                                                self.confusion(66374i32);
                                                            }
                                                        }
                                                    }
                                                    // §917
                                                    r = (r).wrapping_sub(1i32);
                                                    s = __av_mem[crate::ix::U((s) as usize)].hh_rh();
                                                }
                                            }
                                            {
                                                prev_p = self.cur_p;
                                                self.global_prev_p = self.cur_p;
                                            }
                                            self.cur_p = s;
                                            break 'l_done5_f;
                                        }
                                    }
                                    math_node => {
                                        // §914
                                        {
                                            if (__av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1() < L_code) {
                                                auto_breaking = (((__av_mem[crate::ix::U((self.cur_p) as usize)].hh_b1()) % 2) != 0);
                                            }
                                            {
                                                if ((!(__av_mem[crate::ix::U((self.cur_p) as usize)].hh_rh() >= self.hi_mem_min)) && auto_breaking) {
                                                    if (__av_mem[crate::ix::U((__av_mem[crate::ix::U((self.cur_p) as usize)].hh_rh()) as usize)].hh_b0() == glue_node) {
                                                        self.try_break(0i32, unhyphenated);
                                                    }
                                                }
                                                { let __v1258 = ((*self.active_width.at::<6>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1258; }
                                            }
                                        }
                                    }
                                    penalty_node => {
                                        self.try_break(__av_mem[crate::ix::U(((self.cur_p).wrapping_add(1i32)) as usize)].int(), unhyphenated);
                                    }
                                    mark_node | ins_node | adjust_node => {
                                    }
                                    _ => {
                                        self.confusion(66370i32);
                                    }
                                }
                                {
                                    prev_p = self.cur_p;
                                    self.global_prev_p = self.cur_p;
                                }
                                self.cur_p = __av_mem[crate::ix::U((self.cur_p) as usize)].hh_rh();
                            }
                        }
                    }
                    // §911
                    if (self.cur_p == (268435455i32).wrapping_neg()) {
                        // §921
                        {
                            self.try_break((10000i32).wrapping_neg(), hyphenated);
                            if (__av_mem[crate::ix::U((active) as usize)].hh_rh() != last_active) {
                                {
                                    // §922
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
                                    // §921
                                    if (__av_eqtb[crate::ix::U(((7892283i32) - 1) as usize)].int() == 0i32) {
                                        break 'l_done_f;
                                    }
                                    // §923
                                    {
                                        r = __av_mem[crate::ix::U((active) as usize)].hh_rh();
                                        self.actual_looseness = 0i32;
                                        loop {
                                            if (__av_mem[crate::ix::U((r) as usize)].hh_b0() != delta_node) {
                                                {
                                                    self.line_diff = (__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].hh_lh()).wrapping_sub(self.best_line);
                                                    if (((self.line_diff < self.actual_looseness) && (__av_eqtb[crate::ix::U(((7892283i32) - 1) as usize)].int() <= self.line_diff)) || ((self.line_diff > self.actual_looseness) && (__av_eqtb[crate::ix::U(((7892283i32) - 1) as usize)].int() >= self.line_diff))) {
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
                                    // §921
                                    if ((self.actual_looseness == __av_eqtb[crate::ix::U(((7892283i32) - 1) as usize)].int()) || self.final_pass) {
                                        break 'l_done_f;
                                    }
                                }
                            }
                        }
                    }
                    // §913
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
                    while (q != (268435455i32).wrapping_neg()) {
                        {
                            self.cur_p = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                            self.free_node(q, passive_node_size);
                            q = self.cur_p;
                        }
                    }
                    // §911
                    if (!self.second_pass) {
                        {
                            if (__av_eqtb[crate::ix::U(((7892296i32) - 1) as usize)].int() > 0i32) {
                                self.print_nl(66368i32);
                            }
                            self.threshold = __av_eqtb[crate::ix::U(((7892265i32) - 1) as usize)].int();
                            self.second_pass = true;
                            self.final_pass = (__av_eqtb[crate::ix::U(((9006740i32) - 1) as usize)].int() <= 0i32);
                        }
                    } else {
                        {
                            if (__av_eqtb[crate::ix::U(((7892296i32) - 1) as usize)].int() > 0i32) {
                                self.print_nl(66369i32);
                            }
                            { let __v1259 = ((*self.background.at::<6>(crate::ix::U(((2i32) - 1) as usize)))).wrapping_add(__av_eqtb[crate::ix::U(((9006740i32) - 1) as usize)].int()); self.background[crate::ix::U(((2i32) - 1) as usize)] = __v1259; }
                            self.final_pass = true;
                        }
                    }
                }
            }
        }
        if (__av_eqtb[crate::ix::U(((7892296i32) - 1) as usize)].int() > 0i32) {
            {
                self.end_diagnostic(true);
                self.normalize_selector();
            }
        }
        if self.do_last_line_fit {
            // §1664
            if (__av_mem[crate::ix::U(((self.best_bet).wrapping_add(3i32)) as usize)].int() == 0i32) {
                self.do_last_line_fit = false;
            } else {
                {
                    q = self.new_spec(__av_mem[crate::ix::U(((self.last_line_fill).wrapping_add(1i32)) as usize)].hh_lh());
                    self.delete_glue_ref(__av_mem[crate::ix::U(((self.last_line_fill).wrapping_add(1i32)) as usize)].hh_lh());
                    { let __v1260 = ((__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int()).wrapping_add(__av_mem[crate::ix::U(((self.best_bet).wrapping_add(3i32)) as usize)].int())).wrapping_sub(__av_mem[crate::ix::U(((self.best_bet).wrapping_add(4i32)) as usize)].int()); __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_int(__v1260); }
                    __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].set_int(0i32);
                    { let __ix1261 = (self.last_line_fill).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1261) as usize)].set_hh_lh(q); }
                }
            }
        }
        // §924
        self.post_line_break(d);
        // §913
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
        while (q != (268435455i32).wrapping_neg()) {
            {
                self.cur_p = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                self.free_node(q, passive_node_size);
                q = self.cur_p;
            }
        }
        // §863
        self.pack_begin_line = 0i32;
    }

    /// The `eTeX_enabled` function simply returns its first argument as
    /// result.  This argument is `true` if an optional \eTeX\ feature is
    /// currently enabled; otherwise, if the argument is `false`, the function
    /// gives an error message.
    /// @<Declare \eTeX\ procedures for use...
    // §1466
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
                        self.print_nl(65544i32);
                    }
                    self.print(66029i32);
                }
                self.print_cmd_chr(j, k);
                {
                    self.help_ptr = 1i32;
                    self.help_line[crate::ix::U((0i32) as usize)] = 66860i32;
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
    // §1489
    pub fn show_save_groups(&mut self) {
        let mut p: i32 = 0; // §1489
        let mut m: i32 = 0; // §1489
        let mut v: save_pointer = 0; // §1489
        let mut l: quarterword = 0; // §1489
        let mut c: group_code = 0; // §1489
        let mut a: i32 = 0; // §1489
        let mut i: i32 = 0; // §1489
        let mut j: quarterword = 0; // §1489
        let mut s: str_number = 0; // §1489
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_done_f: {
            p = self.nest_ptr;
            { let __v1262 = self.cur_list; self.nest[crate::ix::U((p) as usize)] = __v1262; }
            v = self.save_ptr;
            l = self.cur_level;
            c = self.cur_group;
            self.save_ptr = self.cur_boundary;
            self.cur_level = (self.cur_level).wrapping_sub(1i32);
            a = 1i32;
            self.print_nl(65626i32);
            self.print_ln();
            while true {
                {
                    'l_found_f: {
                        'l_found2_f: {
                            'l_found1_f: {
                                self.print_nl(65661i32);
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
                                self.print(65566i32);
                                match self.cur_group {
                                    simple_group => {
                                        {
                                            p = (p).wrapping_add(1i32);
                                            break 'l_found2_f;
                                        }
                                    }
                                    hbox_group | adjusted_hbox_group => {
                                        s = 66494i32;
                                    }
                                    vbox_group => {
                                        s = 66403i32;
                                    }
                                    vtop_group => {
                                        s = 66493i32;
                                    }
                                    align_group => {
                                        if (a == 0i32) {
                                            {
                                                if (m == (1i32).wrapping_neg()) {
                                                    s = 65835i32;
                                                } else {
                                                    s = 65862i32;
                                                }
                                                a = 1i32;
                                                break 'l_found1_f;
                                            }
                                        } else {
                                            {
                                                if (a == 1i32) {
                                                    self.print(66898i32);
                                                } else {
                                                    self.print_esc(66327i32);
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
                                            self.print_esc(65848i32);
                                            break 'l_found2_f;
                                        }
                                    }
                                    output_group => {
                                        {
                                            self.print_esc(65698i32);
                                            break 'l_found_f;
                                        }
                                    }
                                    math_group => {
                                        break 'l_found2_f;
                                    }
                                    disc_group | math_choice_group => {
                                        {
                                            if (self.cur_group == disc_group) {
                                                self.print_esc(65639i32);
                                            } else {
                                                self.print_esc(65846i32);
                                            }
                                            {
                                                let __for_end_11 = 3i32;
                                                i = 1i32;
                                                while i <= __for_end_11 {
                                                    if (i <= (*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_sub(2i32)) as usize))).int()) {
                                                        self.print(66270i32);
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
                                                self.print_esc(65642i32);
                                            } else {
                                                {
                                                    self.print_esc(65618i32);
                                                    self.print_int((*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_sub(2i32)) as usize))).int());
                                                }
                                            }
                                            break 'l_found2_f;
                                        }
                                    }
                                    vcenter_group => {
                                        {
                                            s = 65863i32;
                                            break 'l_found1_f;
                                        }
                                    }
                                    semi_simple_group => {
                                        {
                                            p = (p).wrapping_add(1i32);
                                            self.print_esc(65825i32);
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
                                                self.print_esc(66286i32);
                                            } else {
                                                self.print_esc(66288i32);
                                            }
                                            break 'l_found_f;
                                        }
                                    }
                                    _ => {}
                                }
                                // §1491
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
                                            self.print(65697i32);
                                        }
                                    } else {
                                        if (i < ship_out_flag) {
                                            {
                                                if (i >= global_box_flag) {
                                                    {
                                                        self.print_esc(66611i32);
                                                        i = (i).wrapping_sub(32768i32);
                                                    }
                                                }
                                                self.print_esc(65860i32);
                                                self.print_int((i).wrapping_sub(1073741824i32));
                                                self.print_char(61i32);
                                            }
                                        } else {
                                            self.print_cmd_chr(leader_ship, (i).wrapping_sub(1073807261i32));
                                        }
                                    }
                                }
                            }
                            // §1489
                            self.print_esc(s);
                            // §1490
                            if ((*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_sub(2i32)) as usize))).int() != 0i32) {
                                {
                                    self.print_char(32i32);
                                    if ((*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_sub(3i32)) as usize))).int() == exactly) {
                                        self.print(66251i32);
                                    } else {
                                        self.print(66252i32);
                                    }
                                    self.print_scaled((*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_sub(2i32)) as usize))).int());
                                    self.print(65697i32);
                                }
                            }
                        }
                        // §1489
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
    // §988
    pub fn new_hyph_exceptions(&mut self) {
        let mut n: i32 = 0; // §988
        let mut j: i32 = 0; // §988
        let mut h: hyph_pointer = 0; // §988
        let mut k: str_number = 0; // §988
        let mut p: halfword = 0; // §988
        let mut q: halfword = 0; // §988
        let mut s: str_number = 0; // §988
        let mut t: str_number = 0; // §988
        let mut u: pool_pointer = 0; // §988
        let mut v: pool_pointer = 0; // §988
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<9606998>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            'l_not_found1_f: {
                self.scan_left_brace();
                if (__av_eqtb[crate::ix::U(((7892314i32) - 1) as usize)].int() <= 0i32) {
                    self.cur_lang = 0i32;
                } else {
                    if (__av_eqtb[crate::ix::U(((7892314i32) - 1) as usize)].int() > biggest_lang) {
                        self.cur_lang = 0i32;
                    } else {
                        self.cur_lang = __av_eqtb[crate::ix::U(((7892314i32) - 1) as usize)].int();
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
            // §989
            p = (268435455i32).wrapping_neg();
            while true {
                {
                    self.get_x_token();
                    'l_reswitch_b: loop {
                        match self.cur_cmd {
                            letter | other_char | char_given => {
                                // §991
                                if (self.cur_chr == 45i32) {
                                    // §992
                                    {
                                        if (n < self.max_hyphenatable_length()) {
                                            {
                                                q = self.get_avail();
                                                __av_mem[crate::ix::U((q) as usize)].set_hh_rh(p);
                                                __av_mem[crate::ix::U((q) as usize)].set_hh_lh(n);
                                                p = q;
                                            }
                                        }
                                    }
                                } else {
                                    // §991
                                    {
                                        if ((self.hyph_index == 0i32) || (self.cur_chr > 255i32)) {
                                            { let __v1263 = __av_eqtb[crate::ix::U((((lc_code_base).wrapping_add(self.cur_chr)) - 1) as usize)].hh_rh(); self.hc[crate::ix::U((0i32) as usize)] = __v1263; }
                                        } else {
                                            if ((*self.trie.at::<1100001>(crate::ix::U(((self.hyph_index).wrapping_add(self.cur_chr)) as usize))).b1() != self.cur_chr) {
                                                self.hc[crate::ix::U((0i32) as usize)] = 0i32;
                                            } else {
                                                { let __v1264 = (*self.trie.at::<1100001>(crate::ix::U(((self.hyph_index).wrapping_add(self.cur_chr)) as usize))).b0(); self.hc[crate::ix::U((0i32) as usize)] = __v1264; }
                                            }
                                        }
                                        if ((*self.hc.at::<4099>(crate::ix::U((0i32) as usize))) == 0i32) {
                                            {
                                                {
                                                    self.dg_mark();
                                                    if (self.interaction == error_stop_mode) {
                                                    }
                                                    if self.file_line_error_style_p {
                                                        self.print_file_line();
                                                    } else {
                                                        self.print_nl(65544i32);
                                                    }
                                                    self.print(66381i32);
                                                }
                                                {
                                                    self.help_ptr = 2i32;
                                                    self.help_line[crate::ix::U((1i32) as usize)] = 66382i32;
                                                    self.help_line[crate::ix::U((0i32) as usize)] = 66383i32;
                                                }
                                                self.error();
                                            }
                                        } else {
                                            if (n < self.max_hyphenatable_length()) {
                                                {
                                                    n = (n).wrapping_add(1i32);
                                                    if ((*self.hc.at::<4099>(crate::ix::U((0i32) as usize))) < 65536i32) {
                                                        { let __v1265 = (*self.hc.at::<4099>(crate::ix::U((0i32) as usize))); self.hc[crate::ix::U((n) as usize)] = __v1265; }
                                                    } else {
                                                        {
                                                            { let __v1266 = ((((*self.hc.at::<4099>(crate::ix::U((0i32) as usize)))).wrapping_sub(65536i32) / 1024i32)).wrapping_add(55296i32); self.hc[crate::ix::U((n) as usize)] = __v1266; }
                                                            n = (n).wrapping_add(1i32);
                                                            { let __v1267 = (((*self.hc.at::<4099>(crate::ix::U((0i32) as usize))) % 1024i32)).wrapping_add(56320i32); self.hc[crate::ix::U((n) as usize)] = __v1267; }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            char_num => {
                                // §989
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
                                        // §993
                                        {
                                            'l_found1_f: {
                                                n = (n).wrapping_add(1i32);
                                                { let __v1268 = self.cur_lang; self.hc[crate::ix::U((n) as usize)] = __v1268; }
                                                {
                                                    if ((self.pool_ptr).wrapping_add(n) > pool_size) {
                                                        self.overflow(65539i32, (pool_size).wrapping_sub(self.init_pool_ptr));
                                                    }
                                                }
                                                h = 0i32;
                                                {
                                                    let __for_end_12 = n;
                                                    j = 1i32;
                                                    while j <= __for_end_12 {
                                                        {
                                                            h = (((h).wrapping_add(h)).wrapping_add((*self.hc.at::<4099>(crate::ix::U((j) as usize)))) % hyph_size);
                                                            {
                                                                if ((*self.hc.at::<4099>(crate::ix::U((j) as usize))) > 65535i32) {
                                                                    {
                                                                        { let __ix1269 = self.pool_ptr; let __v1270 = ((((*self.hc.at::<4099>(crate::ix::U((j) as usize)))).wrapping_sub(65536i32) / 1024i32)).wrapping_add(55296i32); self.str_pool[crate::ix::U((__ix1269) as usize)] = __v1270; }
                                                                        self.pool_ptr = (self.pool_ptr).wrapping_add(1i32);
                                                                        { let __ix1271 = self.pool_ptr; let __v1272 = (((*self.hc.at::<4099>(crate::ix::U((j) as usize))) % 1024i32)).wrapping_add(56320i32); self.str_pool[crate::ix::U((__ix1271) as usize)] = __v1272; }
                                                                        self.pool_ptr = (self.pool_ptr).wrapping_add(1i32);
                                                                    }
                                                                } else {
                                                                    {
                                                                        { let __ix1273 = self.pool_ptr; let __v1274 = (*self.hc.at::<4099>(crate::ix::U((j) as usize))); self.str_pool[crate::ix::U((__ix1273) as usize)] = __v1274; }
                                                                        self.pool_ptr = (self.pool_ptr).wrapping_add(1i32);
                                                                    }
                                                                }
                                                            }
                                                        }
                                                        j = j.wrapping_add(1);
                                                    }
                                                }
                                                s = self.make_string();
                                                // §994
                                                if (self.hyph_count == hyph_size) {
                                                    self.overflow(66384i32, hyph_size);
                                                }
                                                self.hyph_count = (self.hyph_count).wrapping_add(1i32);
                                                while ((*self.hyph_word.at::<8192>(crate::ix::U((h) as usize))) != 0i32) {
                                                    {
                                                        'l_not_found_f: {
                                                            'l_found_f: {
                                                                // §995
                                                                k = (*self.hyph_word.at::<8192>(crate::ix::U((h) as usize)));
                                                                if (self.length(k) < self.length(s)) {
                                                                    break 'l_found_f;
                                                                }
                                                                if (self.length(k) > self.length(s)) {
                                                                    break 'l_not_found_f;
                                                                }
                                                                u = (*self.str_start.at::<565537>(crate::ix::U(((k).wrapping_sub(65536i32)) as usize)));
                                                                v = (*self.str_start.at::<565537>(crate::ix::U(((s).wrapping_sub(65536i32)) as usize)));
                                                                loop {
                                                                    if ((*self.str_pool.at::<6250001>(crate::ix::U((u) as usize))) < (*self.str_pool.at::<6250001>(crate::ix::U((v) as usize)))) {
                                                                        break 'l_found_f;
                                                                    }
                                                                    if ((*self.str_pool.at::<6250001>(crate::ix::U((u) as usize))) > (*self.str_pool.at::<6250001>(crate::ix::U((v) as usize)))) {
                                                                        break 'l_not_found_f;
                                                                    }
                                                                    u = (u).wrapping_add(1i32);
                                                                    v = (v).wrapping_add(1i32);
                                                                    if (u == (*self.str_start.at::<565537>(crate::ix::U((((k).wrapping_add(1i32)).wrapping_sub(65536i32)) as usize)))) { break; }
                                                                }
                                                                {
                                                                    self.str_ptr = (self.str_ptr).wrapping_sub(1i32);
                                                                    self.pool_ptr = (*self.str_start.at::<565537>(crate::ix::U(((self.str_ptr).wrapping_sub(65536i32)) as usize)));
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
                                                        // §994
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
                                    // §989
                                    if (self.cur_cmd == right_brace) {
                                        break 'l_exit_f;
                                    }
                                    n = 0i32;
                                    p = (268435455i32).wrapping_neg();
                                }
                            }
                            _ => {
                                // §990
                                {
                                    {
                                        self.dg_mark();
                                        if (self.interaction == error_stop_mode) {
                                        }
                                        if self.file_line_error_style_p {
                                            self.print_file_line();
                                        } else {
                                            self.print_nl(65544i32);
                                        }
                                        self.print(66029i32);
                                    }
                                    self.print_esc(66377i32);
                                    self.print(66378i32);
                                    {
                                        self.help_ptr = 2i32;
                                        self.help_line[crate::ix::U((1i32) as usize)] = 66379i32;
                                        self.help_line[crate::ix::U((0i32) as usize)] = 66380i32;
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
        // §988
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
    // §1022
    pub fn prune_page_top(&mut self, mut p: halfword, mut s: bool) -> halfword {
        let mut prune_page_top: halfword = 0;
        let mut prev_p: halfword = 0; // §1022
        let mut q: halfword = 0; // §1022
        let mut r: halfword = 0; // §1022
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<9606998>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        prev_p = temp_head;
        __av_mem[crate::ix::U((temp_head) as usize)].set_hh_rh(p);
        while (p != (268435455i32).wrapping_neg()) {
            match __av_mem[crate::ix::U((p) as usize)].hh_b0() {
                hlist_node | vlist_node | rule_node => {
                    // §1023
                    {
                        q = self.new_skip_param(split_top_skip_code);
                        __av_mem[crate::ix::U((prev_p) as usize)].set_hh_rh(q);
                        __av_mem[crate::ix::U((q) as usize)].set_hh_rh(p);
                        if (__av_eqtb[crate::ix::U(((7892341i32) - 1) as usize)].int() > 0i32) {
                            {
                                if (__av_mem[crate::ix::U(((self.temp_ptr).wrapping_add(1i32)) as usize)].int() > __av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].int()) {
                                    { let __ix1275 = (self.temp_ptr).wrapping_add(1i32); let __v1276 = (__av_mem[crate::ix::U(((self.temp_ptr).wrapping_add(1i32)) as usize)].int()).wrapping_sub(__av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].int()); __av_mem[crate::ix::U((__ix1275) as usize)].set_int(__v1276); }
                                } else {
                                    { let __ix1277 = (self.temp_ptr).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1277) as usize)].set_int(0i32); }
                                }
                            }
                        } else {
                            {
                                if (__av_mem[crate::ix::U(((self.temp_ptr).wrapping_add(1i32)) as usize)].int() > __av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int()) {
                                    { let __ix1278 = (self.temp_ptr).wrapping_add(1i32); let __v1279 = (__av_mem[crate::ix::U(((self.temp_ptr).wrapping_add(1i32)) as usize)].int()).wrapping_sub(__av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int()); __av_mem[crate::ix::U((__ix1278) as usize)].set_int(__v1279); }
                                } else {
                                    { let __ix1280 = (self.temp_ptr).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1280) as usize)].set_int(0i32); }
                                }
                            }
                        }
                        p = (268435455i32).wrapping_neg();
                    }
                }
                whatsit_node | mark_node | ins_node => {
                    // §1022
                    {
                        prev_p = p;
                        p = __av_mem[crate::ix::U((prev_p) as usize)].hh_rh();
                    }
                }
                glue_node | kern_node | penalty_node => {
                    {
                        q = p;
                        p = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                        __av_mem[crate::ix::U((q) as usize)].set_hh_rh((268435455i32).wrapping_neg());
                        __av_mem[crate::ix::U((prev_p) as usize)].set_hh_rh(p);
                        if s {
                            {
                                if ((*self.disc_ptr.at::<3>(crate::ix::U(((vsplit_code) - 1) as usize))) == (268435455i32).wrapping_neg()) {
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
                    self.confusion(66395i32);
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
    // §1024
    pub fn vert_break(&mut self, mut p: halfword, mut h: scaled, mut d: scaled) -> halfword {
        let mut vert_break: halfword = 0;
        let mut prev_p: halfword = 0; // §1024
        let mut q: halfword = 0; // §1024
        let mut r: halfword = 0; // §1024
        let mut pi: i32 = 0; // §1024
        let mut b: i32 = 0; // §1024
        let mut least_cost: i32 = 0; // §1024
        let mut best_place: halfword = 0; // §1024
        let mut prev_dp: scaled = 0; // §1024
        let mut t: small_number = 0; // §1024
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<9606998>();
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
                            // §1026
                            if (p == (268435455i32).wrapping_neg()) {
                                pi = (10000i32).wrapping_neg();
                            } else {
                                // §1027
                                match __av_mem[crate::ix::U((p) as usize)].hh_b0() {
                                    hlist_node | vlist_node | rule_node => {
                                        {
                                            { let __v1281 = (((*self.active_width.at::<6>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(prev_dp)).wrapping_add(__av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1281; }
                                            prev_dp = __av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].int();
                                            break 'l_not_found_f;
                                        }
                                    }
                                    whatsit_node => {
                                        // §1425
                                        {
                                            if ((__av_mem[crate::ix::U((p) as usize)].hh_b1() == pic_node) || (__av_mem[crate::ix::U((p) as usize)].hh_b1() == pdf_node)) {
                                                {
                                                    { let __v1282 = (((*self.active_width.at::<6>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(prev_dp)).wrapping_add(__av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1282; }
                                                    prev_dp = __av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].int();
                                                }
                                            }
                                            break 'l_not_found_f;
                                        }
                                    }
                                    glue_node => {
                                        // §1027
                                        if (__av_mem[crate::ix::U((prev_p) as usize)].hh_b0() < math_node) {
                                            pi = 0i32;
                                        } else {
                                            break 'l_L90_f;
                                        }
                                    }
                                    kern_node => {
                                        {
                                            if (__av_mem[crate::ix::U((p) as usize)].hh_rh() == (268435455i32).wrapping_neg()) {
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
                                        self.confusion(66396i32);
                                    }
                                }
                            }
                            // §1028
                            if (pi < inf_penalty) {
                                {
                                    // §1029
                                    if ((*self.active_width.at::<6>(crate::ix::U(((1i32) - 1) as usize))) < h) {
                                        if ((((*self.active_width.at::<6>(crate::ix::U(((3i32) - 1) as usize))) != 0i32) || ((*self.active_width.at::<6>(crate::ix::U(((4i32) - 1) as usize))) != 0i32)) || ((*self.active_width.at::<6>(crate::ix::U(((5i32) - 1) as usize))) != 0i32)) {
                                            b = 0i32;
                                        } else {
                                            b = self.badness((h).wrapping_sub((*self.active_width.at::<6>(crate::ix::U(((1i32) - 1) as usize)))), (*self.active_width.at::<6>(crate::ix::U(((2i32) - 1) as usize))));
                                        }
                                    } else {
                                        if (((*self.active_width.at::<6>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_sub(h) > (*self.active_width.at::<6>(crate::ix::U(((6i32) - 1) as usize)))) {
                                            b = awful_bad;
                                        } else {
                                            b = self.badness(((*self.active_width.at::<6>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_sub(h), (*self.active_width.at::<6>(crate::ix::U(((6i32) - 1) as usize))));
                                        }
                                    }
                                    // §1028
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
                                            self.best_height_plus_depth = ((*self.active_width.at::<6>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(prev_dp);
                                        }
                                    }
                                    if ((b == awful_bad) || (pi <= (10000i32).wrapping_neg())) {
                                        break 'l_done_f;
                                    }
                                }
                            }
                            // §1026
                            if ((__av_mem[crate::ix::U((p) as usize)].hh_b0() < glue_node) || (__av_mem[crate::ix::U((p) as usize)].hh_b0() > kern_node)) {
                                break 'l_not_found_f;
                            }
                        }
                        if (__av_mem[crate::ix::U((p) as usize)].hh_b0() == kern_node) {
                            // §1030
                            q = p;
                        } else {
                            {
                                q = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_lh();
                                { let __ix1283 = (2i32).wrapping_add(__av_mem[crate::ix::U((q) as usize)].hh_b0()); let __v1284 = ((*self.active_width.at::<6>(crate::ix::U((((2i32).wrapping_add(__av_mem[crate::ix::U((q) as usize)].hh_b0())) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].int()); self.active_width[crate::ix::U(((__ix1283) - 1) as usize)] = __v1284; }
                                { let __v1285 = ((*self.active_width.at::<6>(crate::ix::U(((6i32) - 1) as usize)))).wrapping_add(__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int()); self.active_width[crate::ix::U(((6i32) - 1) as usize)] = __v1285; }
                                if ((__av_mem[crate::ix::U((q) as usize)].hh_b1() != normal) && (__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int() != 0i32)) {
                                    {
                                        if self.is_bit_set(__av_eqtb[crate::ix::U(((7892335i32) - 1) as usize)].int(), 1i32) {
                                            {
                                                self.old_selector_ignored_err = self.selector;
                                                self.selector = log_only;
                                                {
                                                    crate::system::wr_ln(&mut self.log_file);
                                                }
                                                {
                                                    crate::system::wr_str(&mut self.log_file, "ignored: ");
                                                }
                                                self.print(66397i32);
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
                                                        self.print_nl(65544i32);
                                                    }
                                                    self.print(66397i32);
                                                }
                                                {
                                                    self.help_ptr = 4i32;
                                                    self.help_line[crate::ix::U((3i32) as usize)] = 66398i32;
                                                    self.help_line[crate::ix::U((2i32) as usize)] = 66399i32;
                                                    self.help_line[crate::ix::U((1i32) as usize)] = 66400i32;
                                                    self.help_line[crate::ix::U((0i32) as usize)] = 66350i32;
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
                        { let __v1286 = (((*self.active_width.at::<6>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(prev_dp)).wrapping_add(__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int()); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1286; }
                        prev_dp = 0i32;
                    }
                    // §1026
                    if (prev_dp > d) {
                        {
                            { let __v1287 = (((*self.active_width.at::<6>(crate::ix::U(((1i32) - 1) as usize)))).wrapping_add(prev_dp)).wrapping_sub(d); self.active_width[crate::ix::U(((1i32) - 1) as usize)] = __v1287; }
                            prev_dp = d;
                        }
                    }
                    // §1024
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
    // §1636
    pub fn do_marks(&mut self, mut a: small_number, mut l: small_number, mut q: halfword) -> bool {
        let mut do_marks: bool = false;
        let mut i: small_number = 0; // §1636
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
                            if (self.cur_ptr != (268435455i32).wrapping_neg()) {
                                if self.do_marks(a, (l).wrapping_add(1i32), self.cur_ptr) {
                                    {
                                        if (((i) % 2) != 0) {
                                            __av_mem[crate::ix::U((((q).wrapping_add((i / 2i32))).wrapping_add(1i32)) as usize)].set_hh_rh((268435455i32).wrapping_neg());
                                        } else {
                                            __av_mem[crate::ix::U((((q).wrapping_add((i / 2i32))).wrapping_add(1i32)) as usize)].set_hh_lh((268435455i32).wrapping_neg());
                                        }
                                        { let __v1288 = (__av_mem[crate::ix::U((q) as usize)].hh_b1()).wrapping_sub(1i32); __av_mem[crate::ix::U((q) as usize)].set_hh_b1(__v1288); }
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
                        q = (268435455i32).wrapping_neg();
                    }
                }
            }
        } else {
            {
                match a {
                    vsplit_init => {
                        // §1637
                        if (__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_rh() != (268435455i32).wrapping_neg()) {
                            {
                                self.delete_token_ref(__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_rh());
                                __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].set_hh_rh((268435455i32).wrapping_neg());
                                self.delete_token_ref(__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].hh_lh());
                                __av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].set_hh_lh((268435455i32).wrapping_neg());
                            }
                        }
                    }
                    fire_up_init => {
                        // §1639
                        if (__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_lh() != (268435455i32).wrapping_neg()) {
                            {
                                if (__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_lh() != (268435455i32).wrapping_neg()) {
                                    self.delete_token_ref(__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_lh());
                                }
                                self.delete_token_ref(__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_rh());
                                __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_rh((268435455i32).wrapping_neg());
                                if (__av_mem[crate::ix::U((__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_lh()) as usize)].hh_rh() == (268435455i32).wrapping_neg()) {
                                    {
                                        self.delete_token_ref(__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_lh());
                                        __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].set_hh_lh((268435455i32).wrapping_neg());
                                    }
                                } else {
                                    { let __ix1289 = __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_lh(); let __v1290 = (__av_mem[crate::ix::U((__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_lh()) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1289) as usize)].set_hh_lh(__v1290); }
                                }
                                { let __v1291 = __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_lh(); __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_lh(__v1291); }
                            }
                        }
                    }
                    fire_up_done => {
                        // §1640
                        if ((__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_lh() != (268435455i32).wrapping_neg()) && (__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_rh() == (268435455i32).wrapping_neg())) {
                            {
                                { let __v1292 = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_lh(); __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_hh_rh(__v1292); }
                                { let __ix1293 = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_lh(); let __v1294 = (__av_mem[crate::ix::U((__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].hh_lh()) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1293) as usize)].set_hh_lh(__v1294); }
                            }
                        }
                    }
                    destroy_marks => {
                        // §1642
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
                                    if (self.cur_ptr != (268435455i32).wrapping_neg()) {
                                        {
                                            self.delete_token_ref(self.cur_ptr);
                                            if (((i) % 2) != 0) {
                                                __av_mem[crate::ix::U((((q).wrapping_add((i / 2i32))).wrapping_add(1i32)) as usize)].set_hh_rh((268435455i32).wrapping_neg());
                                            } else {
                                                __av_mem[crate::ix::U((((q).wrapping_add((i / 2i32))).wrapping_add(1i32)) as usize)].set_hh_lh((268435455i32).wrapping_neg());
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
                // §1636
                if (__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].hh_lh() == (268435455i32).wrapping_neg()) {
                    if (__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].hh_lh() == (268435455i32).wrapping_neg()) {
                        {
                            self.free_node(q, mark_class_node_size);
                            q = (268435455i32).wrapping_neg();
                        }
                    }
                }
            }
        }
        do_marks = (q == (268435455i32).wrapping_neg());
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
    // §1031
    pub fn vsplit(&mut self, mut n: halfword, mut h: scaled) -> halfword {
        let mut vsplit: halfword = 0;
        let mut v: halfword = 0; // §1031
        let mut p: halfword = 0; // §1031
        let mut q: halfword = 0; // §1031
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<9606998>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            'l_done_f: {
                self.cur_val = n;
                if (self.cur_val < 256i32) {
                    v = __av_eqtb[crate::ix::U((((box_base).wrapping_add(self.cur_val)) - 1) as usize)].hh_rh();
                } else {
                    {
                        self.find_sa_element(box_val, self.cur_val, false);
                        if (self.cur_ptr == (268435455i32).wrapping_neg()) {
                            v = (268435455i32).wrapping_neg();
                        } else {
                            v = __av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(1i32)) as usize)].hh_rh();
                        }
                    }
                }
                self.flush_node_list((*self.disc_ptr.at::<3>(crate::ix::U(((vsplit_code) - 1) as usize))));
                self.disc_ptr[crate::ix::U(((vsplit_code) - 1) as usize)] = (268435455i32).wrapping_neg();
                if ((*self.sa_root.at::<8>(crate::ix::U((mark_val) as usize))) != (268435455i32).wrapping_neg()) {
                    if self.do_marks(vsplit_init, 0i32, (*self.sa_root.at::<8>(crate::ix::U((mark_val) as usize)))) {
                        self.sa_root[crate::ix::U((mark_val) as usize)] = (268435455i32).wrapping_neg();
                    }
                }
                if ((*self.cur_mark.at::<5>(crate::ix::U((split_first_mark_code) as usize))) != (268435455i32).wrapping_neg()) {
                    {
                        self.delete_token_ref((*self.cur_mark.at::<5>(crate::ix::U((split_first_mark_code) as usize))));
                        self.cur_mark[crate::ix::U((split_first_mark_code) as usize)] = (268435455i32).wrapping_neg();
                        self.delete_token_ref((*self.cur_mark.at::<5>(crate::ix::U((split_bot_mark_code) as usize))));
                        self.cur_mark[crate::ix::U((split_bot_mark_code) as usize)] = (268435455i32).wrapping_neg();
                    }
                }
                // §1032
                if (v == (268435455i32).wrapping_neg()) {
                    {
                        vsplit = (268435455i32).wrapping_neg();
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
                                self.print_nl(65544i32);
                            }
                            self.print(65626i32);
                        }
                        self.print_esc(66401i32);
                        self.print(66402i32);
                        self.print_esc(66403i32);
                        {
                            self.help_ptr = 2i32;
                            self.help_line[crate::ix::U((1i32) as usize)] = 66404i32;
                            self.help_line[crate::ix::U((0i32) as usize)] = 66405i32;
                        }
                        self.error();
                        vsplit = (268435455i32).wrapping_neg();
                        break 'l_exit_f;
                    }
                }
                // §1031
                q = self.vert_break(__av_mem[crate::ix::U(((v).wrapping_add(5i32)) as usize)].hh_rh(), h, __av_eqtb[crate::ix::U(((9006726i32) - 1) as usize)].int());
                // §1033
                p = __av_mem[crate::ix::U(((v).wrapping_add(5i32)) as usize)].hh_rh();
                if (p == q) {
                    __av_mem[crate::ix::U(((v).wrapping_add(5i32)) as usize)].set_hh_rh((268435455i32).wrapping_neg());
                } else {
                    while true {
                        {
                            if (__av_mem[crate::ix::U((p) as usize)].hh_b0() == mark_node) {
                                if (__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_lh() != 0i32) {
                                    // §1638
                                    {
                                        self.find_sa_element(mark_val, __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_lh(), true);
                                        if (__av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(2i32)) as usize)].hh_rh() == (268435455i32).wrapping_neg()) {
                                            {
                                                { let __ix1295 = (self.cur_ptr).wrapping_add(2i32); let __v1296 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1295) as usize)].set_hh_rh(__v1296); }
                                                { let __ix1297 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); let __v1298 = (__av_mem[crate::ix::U((__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh()) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1297) as usize)].set_hh_lh(__v1298); }
                                            }
                                        } else {
                                            self.delete_token_ref(__av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(3i32)) as usize)].hh_lh());
                                        }
                                        { let __ix1299 = (self.cur_ptr).wrapping_add(3i32); let __v1300 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1299) as usize)].set_hh_lh(__v1300); }
                                        { let __ix1301 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); let __v1302 = (__av_mem[crate::ix::U((__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh()) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1301) as usize)].set_hh_lh(__v1302); }
                                    }
                                } else {
                                    // §1033
                                    if ((*self.cur_mark.at::<5>(crate::ix::U((split_first_mark_code) as usize))) == (268435455i32).wrapping_neg()) {
                                        {
                                            { let __v1303 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); self.cur_mark[crate::ix::U((split_first_mark_code) as usize)] = __v1303; }
                                            { let __v1304 = (*self.cur_mark.at::<5>(crate::ix::U((split_first_mark_code) as usize))); self.cur_mark[crate::ix::U((split_bot_mark_code) as usize)] = __v1304; }
                                            { let __ix1305 = (*self.cur_mark.at::<5>(crate::ix::U((split_first_mark_code) as usize))); let __v1306 = (__av_mem[crate::ix::U(((*self.cur_mark.at::<5>(crate::ix::U((split_first_mark_code) as usize)))) as usize)].hh_lh()).wrapping_add(2i32); __av_mem[crate::ix::U((__ix1305) as usize)].set_hh_lh(__v1306); }
                                        }
                                    } else {
                                        {
                                            self.delete_token_ref((*self.cur_mark.at::<5>(crate::ix::U((split_bot_mark_code) as usize))));
                                            { let __v1307 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); self.cur_mark[crate::ix::U((split_bot_mark_code) as usize)] = __v1307; }
                                            { let __ix1308 = (*self.cur_mark.at::<5>(crate::ix::U((split_bot_mark_code) as usize))); let __v1309 = (__av_mem[crate::ix::U(((*self.cur_mark.at::<5>(crate::ix::U((split_bot_mark_code) as usize)))) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1308) as usize)].set_hh_lh(__v1309); }
                                        }
                                    }
                                }
                            }
                            if (__av_mem[crate::ix::U((p) as usize)].hh_rh() == q) {
                                {
                                    __av_mem[crate::ix::U((p) as usize)].set_hh_rh((268435455i32).wrapping_neg());
                                    break 'l_done_f;
                                }
                            }
                            p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                        }
                    }
                }
            }
            // §1031
            q = self.prune_page_top(q, (__av_eqtb[crate::ix::U(((7892332i32) - 1) as usize)].int() > 0i32));
            p = __av_mem[crate::ix::U(((v).wrapping_add(5i32)) as usize)].hh_rh();
            self.free_node(v, box_node_size);
            if (q != (268435455i32).wrapping_neg()) {
                q = self.vpackage(q, 0i32, additional, max_dimen);
            }
            if (self.cur_val < 256i32) {
                { let __ix1310 = (box_base).wrapping_add(self.cur_val); __av_eqtb[crate::ix::U(((__ix1310) - 1) as usize)].set_hh_rh(q); }
            } else {
                {
                    self.find_sa_element(box_val, self.cur_val, false);
                    if (self.cur_ptr != (268435455i32).wrapping_neg()) {
                        {
                            { let __ix1311 = (self.cur_ptr).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1311) as usize)].set_hh_rh(q); }
                            { let __ix1312 = (self.cur_ptr).wrapping_add(1i32); let __v1313 = (__av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(1i32)) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1312) as usize)].set_hh_lh(__v1313); }
                            self.delete_sa_ref(self.cur_ptr);
                        }
                    }
                }
            }
            vsplit = self.vpackage(p, h, exactly, __av_eqtb[crate::ix::U(((9006726i32) - 1) as usize)].int());
        }
        vsplit
    }

    // §1039
    pub fn print_totals(&mut self) {
        self.print_scaled((*self.page_so_far.at::<8>(crate::ix::U((1i32) as usize))));
        if ((*self.page_so_far.at::<8>(crate::ix::U((2i32) as usize))) != 0i32) {
            {
                self.print(65598i32);
                self.print_scaled((*self.page_so_far.at::<8>(crate::ix::U((2i32) as usize))));
                self.print(65626i32);
            }
        }
        if ((*self.page_so_far.at::<8>(crate::ix::U((3i32) as usize))) != 0i32) {
            {
                self.print(65598i32);
                self.print_scaled((*self.page_so_far.at::<8>(crate::ix::U((3i32) as usize))));
                self.print(65597i32);
            }
        }
        if ((*self.page_so_far.at::<8>(crate::ix::U((4i32) as usize))) != 0i32) {
            {
                self.print(65598i32);
                self.print_scaled((*self.page_so_far.at::<8>(crate::ix::U((4i32) as usize))));
                self.print(66414i32);
            }
        }
        if ((*self.page_so_far.at::<8>(crate::ix::U((5i32) as usize))) != 0i32) {
            {
                self.print(65598i32);
                self.print_scaled((*self.page_so_far.at::<8>(crate::ix::U((5i32) as usize))));
                self.print(66415i32);
            }
        }
        if ((*self.page_so_far.at::<8>(crate::ix::U((6i32) as usize))) != 0i32) {
            {
                self.print(65599i32);
                self.print_scaled((*self.page_so_far.at::<8>(crate::ix::U((6i32) as usize))));
            }
        }
    }

    /// Here is a procedure that is called when the `page_contents` is changing
    /// from `empty` to `inserts_only` or `box_there`.
    // §1041
    pub fn freeze_page_specs(&mut self, mut s: small_number) {
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<9606998>();
        self.page_contents = s;
        { let __v1314 = __av_eqtb[crate::ix::U(((9006724i32) - 1) as usize)].int(); self.page_so_far[crate::ix::U((0i32) as usize)] = __v1314; }
        self.page_max_depth = __av_eqtb[crate::ix::U(((9006725i32) - 1) as usize)].int();
        self.page_so_far[crate::ix::U((7i32) as usize)] = 0i32;
        self.page_so_far[crate::ix::U((1i32) as usize)] = 0i32;
        self.page_so_far[crate::ix::U((2i32) as usize)] = 0i32;
        self.page_so_far[crate::ix::U((3i32) as usize)] = 0i32;
        self.page_so_far[crate::ix::U((4i32) as usize)] = 0i32;
        self.page_so_far[crate::ix::U((5i32) as usize)] = 0i32;
        self.page_so_far[crate::ix::U((6i32) as usize)] = 0i32;
        self.least_page_cost = awful_bad;
        if (__av_eqtb[crate::ix::U(((7892297i32) - 1) as usize)].int() > 0i32) {
            {
                self.begin_diagnostic();
                self.print_nl(66423i32);
                self.print_scaled((*self.page_so_far.at::<8>(crate::ix::U((0i32) as usize))));
                self.print(66424i32);
                self.print_scaled(self.page_max_depth);
                self.end_diagnostic(false);
            }
        }
    }

    /// At certain times box 255 is supposed to be void (i.e., `null`),
    /// or an insertion box is supposed to be ready to accept a vertical list.
    /// If not, an error message is printed, and the following subroutine
    /// flushes the unwanted contents, reporting them to the user.
    // §1046
    pub fn box_error(&mut self, mut n: eight_bits) {
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<9606998>();
        self.error();
        self.begin_diagnostic();
        self.print_nl(66238i32);
        self.show_box(__av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].hh_rh());
        self.end_diagnostic(true);
        self.flush_node_list(__av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].hh_rh());
        __av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].set_hh_rh((268435455i32).wrapping_neg());
    }

    /// The following procedure guarantees that a given box register
    /// does not contain an \.{\\hbox}.
    // §1047
    pub fn ensure_vbox(&mut self, mut n: eight_bits) {
        let mut p: halfword = 0; // §1047
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<9606998>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        p = __av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].hh_rh();
        if (p != (268435455i32).wrapping_neg()) {
            if (__av_mem[crate::ix::U((p) as usize)].hh_b0() == hlist_node) {
                {
                    {
                        self.dg_mark();
                        if (self.interaction == error_stop_mode) {
                        }
                        if self.file_line_error_style_p {
                            self.print_file_line();
                        } else {
                            self.print_nl(65544i32);
                        }
                        self.print(66425i32);
                    }
                    {
                        self.help_ptr = 3i32;
                        self.help_line[crate::ix::U((2i32) as usize)] = 66426i32;
                        self.help_line[crate::ix::U((1i32) as usize)] = 66427i32;
                        self.help_line[crate::ix::U((0i32) as usize)] = 66428i32;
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
    // §1066
    pub fn fire_up(&mut self, mut c: halfword) {
        let mut p: halfword = 0; // §1066
        let mut q: halfword = 0; // §1066
        let mut r: halfword = 0; // §1066
        let mut s: halfword = 0; // §1066
        let mut prev_p: halfword = 0; // §1066
        let mut n: i32 = 0; // §1066
        let mut wait: bool = false; // §1066
        let mut save_vbadness: i32 = 0; // §1066
        let mut save_vfuzz: scaled = 0; // §1066
        let mut save_split_top_skip: halfword = 0; // §1066
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<9606998>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            // §1067
            if (__av_mem[crate::ix::U((self.best_page_break) as usize)].hh_b0() == penalty_node) {
                {
                    self.geq_word_define(7892303i32, __av_mem[crate::ix::U(((self.best_page_break).wrapping_add(1i32)) as usize)].int());
                    { let __ix1315 = (self.best_page_break).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1315) as usize)].set_int(inf_penalty); }
                }
            } else {
                self.geq_word_define(7892303i32, inf_penalty);
            }
            // §1066
            if ((*self.sa_root.at::<8>(crate::ix::U((mark_val) as usize))) != (268435455i32).wrapping_neg()) {
                if self.do_marks(fire_up_init, 0i32, (*self.sa_root.at::<8>(crate::ix::U((mark_val) as usize)))) {
                    self.sa_root[crate::ix::U((mark_val) as usize)] = (268435455i32).wrapping_neg();
                }
            }
            if ((*self.cur_mark.at::<5>(crate::ix::U((bot_mark_code) as usize))) != (268435455i32).wrapping_neg()) {
                {
                    if ((*self.cur_mark.at::<5>(crate::ix::U((top_mark_code) as usize))) != (268435455i32).wrapping_neg()) {
                        self.delete_token_ref((*self.cur_mark.at::<5>(crate::ix::U((top_mark_code) as usize))));
                    }
                    { let __v1316 = (*self.cur_mark.at::<5>(crate::ix::U((bot_mark_code) as usize))); self.cur_mark[crate::ix::U((top_mark_code) as usize)] = __v1316; }
                    { let __ix1317 = (*self.cur_mark.at::<5>(crate::ix::U((top_mark_code) as usize))); let __v1318 = (__av_mem[crate::ix::U(((*self.cur_mark.at::<5>(crate::ix::U((top_mark_code) as usize)))) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1317) as usize)].set_hh_lh(__v1318); }
                    self.delete_token_ref((*self.cur_mark.at::<5>(crate::ix::U((first_mark_code) as usize))));
                    self.cur_mark[crate::ix::U((first_mark_code) as usize)] = (268435455i32).wrapping_neg();
                }
            }
            // §1068
            if (c == self.best_page_break) {
                self.best_page_break = (268435455i32).wrapping_neg();
            }
            // §1069
            if (__av_eqtb[crate::ix::U(((1206822i32) - 1) as usize)].hh_rh() != (268435455i32).wrapping_neg()) {
                {
                    {
                        self.dg_mark();
                        if (self.interaction == error_stop_mode) {
                        }
                        if self.file_line_error_style_p {
                            self.print_file_line();
                        } else {
                            self.print_nl(65544i32);
                        }
                        self.print(65626i32);
                    }
                    self.print_esc(65709i32);
                    self.print(66439i32);
                    {
                        self.help_ptr = 2i32;
                        self.help_line[crate::ix::U((1i32) as usize)] = 66440i32;
                        self.help_line[crate::ix::U((0i32) as usize)] = 66428i32;
                    }
                    self.box_error(255i32);
                }
            }
            // §1068
            self.insert_penalties = 0i32;
            save_split_top_skip = __av_eqtb[crate::ix::U(((1205774i32) - 1) as usize)].hh_rh();
            if (__av_eqtb[crate::ix::U(((7892317i32) - 1) as usize)].int() <= 0i32) {
                // §1072
                {
                    r = __av_mem[crate::ix::U((page_ins_head) as usize)].hh_rh();
                    while (r != page_ins_head) {
                        {
                            if (__av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].hh_lh() != (268435455i32).wrapping_neg()) {
                                {
                                    n = __av_mem[crate::ix::U((r) as usize)].hh_b1();
                                    self.ensure_vbox(n);
                                    if (__av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].hh_rh() == (268435455i32).wrapping_neg()) {
                                        { let __v1319 = self.new_null_box(); __av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].set_hh_rh(__v1319); }
                                    }
                                    p = (__av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].hh_rh()).wrapping_add(5i32);
                                    while (__av_mem[crate::ix::U((p) as usize)].hh_rh() != (268435455i32).wrapping_neg()) {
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
            // §1068
            q = hold_head;
            __av_mem[crate::ix::U((q) as usize)].set_hh_rh((268435455i32).wrapping_neg());
            prev_p = page_head;
            p = __av_mem[crate::ix::U((prev_p) as usize)].hh_rh();
            while (p != self.best_page_break) {
                {
                    if (__av_mem[crate::ix::U((p) as usize)].hh_b0() == ins_node) {
                        {
                            if (__av_eqtb[crate::ix::U(((7892317i32) - 1) as usize)].int() <= 0i32) {
                                // §1074
                                {
                                    r = __av_mem[crate::ix::U((page_ins_head) as usize)].hh_rh();
                                    while (__av_mem[crate::ix::U((r) as usize)].hh_b1() != __av_mem[crate::ix::U((p) as usize)].hh_b1()) {
                                        r = __av_mem[crate::ix::U((r) as usize)].hh_rh();
                                    }
                                    if (__av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].hh_lh() == (268435455i32).wrapping_neg()) {
                                        wait = true;
                                    } else {
                                        {
                                            wait = false;
                                            s = __av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].hh_rh();
                                            { let __v1320 = __av_mem[crate::ix::U(((p).wrapping_add(4i32)) as usize)].hh_lh(); __av_mem[crate::ix::U((s) as usize)].set_hh_rh(__v1320); }
                                            if (__av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].hh_lh() == p) {
                                                // §1075
                                                {
                                                    if (__av_mem[crate::ix::U((r) as usize)].hh_b0() == split_up) {
                                                        if ((__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].hh_lh() == p) && (__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].hh_rh() != (268435455i32).wrapping_neg())) {
                                                            {
                                                                while (__av_mem[crate::ix::U((s) as usize)].hh_rh() != __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].hh_rh()) {
                                                                    s = __av_mem[crate::ix::U((s) as usize)].hh_rh();
                                                                }
                                                                __av_mem[crate::ix::U((s) as usize)].set_hh_rh((268435455i32).wrapping_neg());
                                                                { let __v1321 = __av_mem[crate::ix::U(((p).wrapping_add(4i32)) as usize)].hh_rh(); __av_eqtb[crate::ix::U(((1205774i32) - 1) as usize)].set_hh_rh(__v1321); }
                                                                { let __v1322 = self.prune_page_top(__av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].hh_rh(), false); __av_mem[crate::ix::U(((p).wrapping_add(4i32)) as usize)].set_hh_lh(__v1322); }
                                                                if (__av_mem[crate::ix::U(((p).wrapping_add(4i32)) as usize)].hh_lh() != (268435455i32).wrapping_neg()) {
                                                                    {
                                                                        self.temp_ptr = self.vpackage(__av_mem[crate::ix::U(((p).wrapping_add(4i32)) as usize)].hh_lh(), 0i32, additional, max_dimen);
                                                                        { let __v1323 = (__av_mem[crate::ix::U(((self.temp_ptr).wrapping_add(3i32)) as usize)].int()).wrapping_add(__av_mem[crate::ix::U(((self.temp_ptr).wrapping_add(2i32)) as usize)].int()); __av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].set_int(__v1323); }
                                                                        self.free_node(self.temp_ptr, box_node_size);
                                                                        wait = true;
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                    __av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].set_hh_lh((268435455i32).wrapping_neg());
                                                    n = __av_mem[crate::ix::U((r) as usize)].hh_b1();
                                                    self.temp_ptr = __av_mem[crate::ix::U(((__av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].hh_rh()).wrapping_add(5i32)) as usize)].hh_rh();
                                                    self.free_node(__av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].hh_rh(), box_node_size);
                                                    { let __v1324 = self.vpackage(self.temp_ptr, 0i32, additional, max_dimen); __av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].set_hh_rh(__v1324); }
                                                }
                                            } else {
                                                // §1074
                                                {
                                                    while (__av_mem[crate::ix::U((s) as usize)].hh_rh() != (268435455i32).wrapping_neg()) {
                                                        s = __av_mem[crate::ix::U((s) as usize)].hh_rh();
                                                    }
                                                    __av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].set_hh_rh(s);
                                                }
                                            }
                                        }
                                    }
                                    // §1076
                                    { let __v1325 = __av_mem[crate::ix::U((p) as usize)].hh_rh(); __av_mem[crate::ix::U((prev_p) as usize)].set_hh_rh(__v1325); }
                                    __av_mem[crate::ix::U((p) as usize)].set_hh_rh((268435455i32).wrapping_neg());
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
                        // §1068
                        if (__av_mem[crate::ix::U((p) as usize)].hh_b0() == mark_node) {
                            if (__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_lh() != 0i32) {
                                // §1641
                                {
                                    self.find_sa_element(mark_val, __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_lh(), true);
                                    if (__av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(1i32)) as usize)].hh_rh() == (268435455i32).wrapping_neg()) {
                                        {
                                            { let __ix1326 = (self.cur_ptr).wrapping_add(1i32); let __v1327 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1326) as usize)].set_hh_rh(__v1327); }
                                            { let __ix1328 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); let __v1329 = (__av_mem[crate::ix::U((__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh()) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1328) as usize)].set_hh_lh(__v1329); }
                                        }
                                    }
                                    if (__av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(2i32)) as usize)].hh_lh() != (268435455i32).wrapping_neg()) {
                                        self.delete_token_ref(__av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(2i32)) as usize)].hh_lh());
                                    }
                                    { let __ix1330 = (self.cur_ptr).wrapping_add(2i32); let __v1331 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1330) as usize)].set_hh_lh(__v1331); }
                                    { let __ix1332 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); let __v1333 = (__av_mem[crate::ix::U((__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh()) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1332) as usize)].set_hh_lh(__v1333); }
                                }
                            } else {
                                // §1070
                                {
                                    if ((*self.cur_mark.at::<5>(crate::ix::U((first_mark_code) as usize))) == (268435455i32).wrapping_neg()) {
                                        {
                                            { let __v1334 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); self.cur_mark[crate::ix::U((first_mark_code) as usize)] = __v1334; }
                                            { let __ix1335 = (*self.cur_mark.at::<5>(crate::ix::U((first_mark_code) as usize))); let __v1336 = (__av_mem[crate::ix::U(((*self.cur_mark.at::<5>(crate::ix::U((first_mark_code) as usize)))) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1335) as usize)].set_hh_lh(__v1336); }
                                        }
                                    }
                                    if ((*self.cur_mark.at::<5>(crate::ix::U((bot_mark_code) as usize))) != (268435455i32).wrapping_neg()) {
                                        self.delete_token_ref((*self.cur_mark.at::<5>(crate::ix::U((bot_mark_code) as usize))));
                                    }
                                    { let __v1337 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); self.cur_mark[crate::ix::U((bot_mark_code) as usize)] = __v1337; }
                                    { let __ix1338 = (*self.cur_mark.at::<5>(crate::ix::U((bot_mark_code) as usize))); let __v1339 = (__av_mem[crate::ix::U(((*self.cur_mark.at::<5>(crate::ix::U((bot_mark_code) as usize)))) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1338) as usize)].set_hh_lh(__v1339); }
                                }
                            }
                        }
                    }
                    // §1068
                    prev_p = p;
                    p = __av_mem[crate::ix::U((prev_p) as usize)].hh_rh();
                }
            }
            __av_eqtb[crate::ix::U(((1205774i32) - 1) as usize)].set_hh_rh(save_split_top_skip);
            // §1071
            if (p != (268435455i32).wrapping_neg()) {
                {
                    if (__av_mem[crate::ix::U((contrib_head) as usize)].hh_rh() == (268435455i32).wrapping_neg()) {
                        if (self.nest_ptr == 0i32) {
                            self.cur_list.tail_field = self.page_tail;
                        } else {
                            self.nest[crate::ix::U((0i32) as usize)].tail_field = self.page_tail;
                        }
                    }
                    { let __ix1340 = self.page_tail; let __v1341 = __av_mem[crate::ix::U((contrib_head) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1340) as usize)].set_hh_rh(__v1341); }
                    __av_mem[crate::ix::U((contrib_head) as usize)].set_hh_rh(p);
                    __av_mem[crate::ix::U((prev_p) as usize)].set_hh_rh((268435455i32).wrapping_neg());
                }
            }
            save_vbadness = __av_eqtb[crate::ix::U(((7892291i32) - 1) as usize)].int();
            __av_eqtb[crate::ix::U(((7892291i32) - 1) as usize)].set_int(inf_bad);
            save_vfuzz = __av_eqtb[crate::ix::U(((9006729i32) - 1) as usize)].int();
            __av_eqtb[crate::ix::U(((9006729i32) - 1) as usize)].set_int(max_dimen);
            { let __v1342 = self.vpackage(__av_mem[crate::ix::U((page_head) as usize)].hh_rh(), self.best_size, exactly, self.page_max_depth); __av_eqtb[crate::ix::U(((1206822i32) - 1) as usize)].set_hh_rh(__v1342); }
            __av_eqtb[crate::ix::U(((7892291i32) - 1) as usize)].set_int(save_vbadness);
            __av_eqtb[crate::ix::U(((9006729i32) - 1) as usize)].set_int(save_vfuzz);
            if (self.last_glue != max_halfword) {
                self.delete_glue_ref(self.last_glue);
            }
            // §1045
            self.page_contents = empty;
            self.page_tail = page_head;
            __av_mem[crate::ix::U((page_head) as usize)].set_hh_rh((268435455i32).wrapping_neg());
            self.last_glue = max_halfword;
            self.last_penalty = 0i32;
            self.last_kern = 0i32;
            self.last_node_type = (1i32).wrapping_neg();
            self.page_so_far[crate::ix::U((7i32) as usize)] = 0i32;
            self.page_max_depth = 0i32;
            // §1071
            if (q != hold_head) {
                {
                    { let __v1343 = __av_mem[crate::ix::U((hold_head) as usize)].hh_rh(); __av_mem[crate::ix::U((page_head) as usize)].set_hh_rh(__v1343); }
                    self.page_tail = q;
                }
            }
            // §1073
            r = __av_mem[crate::ix::U((page_ins_head) as usize)].hh_rh();
            while (r != page_ins_head) {
                {
                    q = __av_mem[crate::ix::U((r) as usize)].hh_rh();
                    self.free_node(r, page_ins_node_size);
                    r = q;
                }
            }
            __av_mem[crate::ix::U((page_ins_head) as usize)].set_hh_rh(page_ins_head);
            // §1066
            if ((*self.sa_root.at::<8>(crate::ix::U((mark_val) as usize))) != (268435455i32).wrapping_neg()) {
                if self.do_marks(fire_up_done, 0i32, (*self.sa_root.at::<8>(crate::ix::U((mark_val) as usize)))) {
                    self.sa_root[crate::ix::U((mark_val) as usize)] = (268435455i32).wrapping_neg();
                }
            }
            if (((*self.cur_mark.at::<5>(crate::ix::U((top_mark_code) as usize))) != (268435455i32).wrapping_neg()) && ((*self.cur_mark.at::<5>(crate::ix::U((first_mark_code) as usize))) == (268435455i32).wrapping_neg())) {
                {
                    { let __v1344 = (*self.cur_mark.at::<5>(crate::ix::U((top_mark_code) as usize))); self.cur_mark[crate::ix::U((first_mark_code) as usize)] = __v1344; }
                    { let __ix1345 = (*self.cur_mark.at::<5>(crate::ix::U((top_mark_code) as usize))); let __v1346 = (__av_mem[crate::ix::U(((*self.cur_mark.at::<5>(crate::ix::U((top_mark_code) as usize)))) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1345) as usize)].set_hh_lh(__v1346); }
                }
            }
            if (__av_eqtb[crate::ix::U(((output_routine_loc) - 1) as usize)].hh_rh() != (268435455i32).wrapping_neg()) {
                if (self.dead_cycles >= __av_eqtb[crate::ix::U(((7892304i32) - 1) as usize)].int()) {
                    // §1078
                    {
                        {
                            self.dg_mark();
                            if (self.interaction == error_stop_mode) {
                            }
                            if self.file_line_error_style_p {
                                self.print_file_line();
                            } else {
                                self.print_nl(65544i32);
                            }
                            self.print(66441i32);
                        }
                        self.print_int(self.dead_cycles);
                        self.print(66442i32);
                        {
                            self.help_ptr = 3i32;
                            self.help_line[crate::ix::U((2i32) as usize)] = 66443i32;
                            self.help_line[crate::ix::U((1i32) as usize)] = 66444i32;
                            self.help_line[crate::ix::U((0i32) as usize)] = 66445i32;
                        }
                        self.error();
                    }
                } else {
                    // §1079
                    {
                        self.output_active = true;
                        self.dead_cycles = (self.dead_cycles).wrapping_add(1i32);
                        self.push_nest();
                        self.cur_list.mode_field = (1i32).wrapping_neg();
                        self.cur_list.aux_field.set_int((65536000i32).wrapping_neg());
                        self.cur_list.ml_field = (self.line).wrapping_neg();
                        self.begin_token_list(__av_eqtb[crate::ix::U(((output_routine_loc) - 1) as usize)].hh_rh(), output_text);
                        self.new_save_level(output_group);
                        self.normal_paragraph();
                        self.scan_left_brace();
                        break 'l_exit_f;
                    }
                }
            }
            // §1077
            {
                if (__av_mem[crate::ix::U((page_head) as usize)].hh_rh() != (268435455i32).wrapping_neg()) {
                    {
                        if (__av_mem[crate::ix::U((contrib_head) as usize)].hh_rh() == (268435455i32).wrapping_neg()) {
                            if (self.nest_ptr == 0i32) {
                                self.cur_list.tail_field = self.page_tail;
                            } else {
                                self.nest[crate::ix::U((0i32) as usize)].tail_field = self.page_tail;
                            }
                        } else {
                            { let __ix1347 = self.page_tail; let __v1348 = __av_mem[crate::ix::U((contrib_head) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1347) as usize)].set_hh_rh(__v1348); }
                        }
                        { let __v1349 = __av_mem[crate::ix::U((page_head) as usize)].hh_rh(); __av_mem[crate::ix::U((contrib_head) as usize)].set_hh_rh(__v1349); }
                        __av_mem[crate::ix::U((page_head) as usize)].set_hh_rh((268435455i32).wrapping_neg());
                        self.page_tail = page_head;
                    }
                }
                self.flush_node_list((*self.disc_ptr.at::<3>(crate::ix::U(((last_box_code) - 1) as usize))));
                self.disc_ptr[crate::ix::U(((last_box_code) - 1) as usize)] = (268435455i32).wrapping_neg();
                self.ship_out(__av_eqtb[crate::ix::U(((1206822i32) - 1) as usize)].hh_rh());
                __av_eqtb[crate::ix::U(((1206822i32) - 1) as usize)].set_hh_rh((268435455i32).wrapping_neg());
            }
        }
        // §1066
    }

    /// \TeX\ is not always in vertical mode at the time `build_page`
    /// is called; the current mode reflects what \TeX\ should return to, after
    /// the contribution list has been emptied. A call on `build_page` should
    /// be immediately followed by ``goto big_switch`', which is \TeX's central
    /// control point.
    // §1048
    pub fn build_page(&mut self) {
        let mut p: halfword = 0; // §1048
        let mut q: halfword = 0; // §1048
        let mut r: halfword = 0; // §1048
        let mut b: i32 = 0; // §1048
        let mut c: i32 = 0; // §1048
        let mut pi: i32 = 0; // §1048
        let mut n: i32 = 0; // §1048
        let mut delta: scaled = 0; // §1048
        let mut h: scaled = 0; // §1048
        let mut w: scaled = 0; // §1048
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<9606998>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            if ((__av_mem[crate::ix::U((contrib_head) as usize)].hh_rh() == (268435455i32).wrapping_neg()) || self.output_active) {
                break 'l_exit_f;
            }
            loop {
                // goto labels: continue, L90, L80, done1, done
                let mut __goto_1: i32 = 0;
                'l_dispatch_1: loop {
                    if __goto_1 <= 0 {
                        p = __av_mem[crate::ix::U((contrib_head) as usize)].hh_rh();
                        // §1050
                        if (self.last_glue != max_halfword) {
                            self.delete_glue_ref(self.last_glue);
                        }
                        self.last_penalty = 0i32;
                        self.last_kern = 0i32;
                        self.last_node_type = (__av_mem[crate::ix::U((p) as usize)].hh_b0()).wrapping_add(1i32);
                        if (__av_mem[crate::ix::U((p) as usize)].hh_b0() == glue_node) {
                            {
                                self.last_glue = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_lh();
                                { let __ix1350 = self.last_glue; let __v1351 = (__av_mem[crate::ix::U((self.last_glue) as usize)].hh_rh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1350) as usize)].set_hh_rh(__v1351); }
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
                        // §1054
                        match __av_mem[crate::ix::U((p) as usize)].hh_b0() {
                            hlist_node | vlist_node | rule_node => {
                                if (self.page_contents < box_there) {
                                    // §1055
                                    {
                                        if (self.page_contents == empty) {
                                            self.freeze_page_specs(box_there);
                                        } else {
                                            self.page_contents = box_there;
                                        }
                                        q = self.new_skip_param(top_skip_code);
                                        if (__av_eqtb[crate::ix::U(((7892341i32) - 1) as usize)].int() > 0i32) {
                                            {
                                                if (__av_mem[crate::ix::U(((self.temp_ptr).wrapping_add(1i32)) as usize)].int() > __av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].int()) {
                                                    { let __ix1352 = (self.temp_ptr).wrapping_add(1i32); let __v1353 = (__av_mem[crate::ix::U(((self.temp_ptr).wrapping_add(1i32)) as usize)].int()).wrapping_sub(__av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].int()); __av_mem[crate::ix::U((__ix1352) as usize)].set_int(__v1353); }
                                                } else {
                                                    { let __ix1354 = (self.temp_ptr).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1354) as usize)].set_int(0i32); }
                                                }
                                            }
                                        } else {
                                            {
                                                if (__av_mem[crate::ix::U(((self.temp_ptr).wrapping_add(1i32)) as usize)].int() > __av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int()) {
                                                    { let __ix1355 = (self.temp_ptr).wrapping_add(1i32); let __v1356 = (__av_mem[crate::ix::U(((self.temp_ptr).wrapping_add(1i32)) as usize)].int()).wrapping_sub(__av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int()); __av_mem[crate::ix::U((__ix1355) as usize)].set_int(__v1356); }
                                                } else {
                                                    { let __ix1357 = (self.temp_ptr).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1357) as usize)].set_int(0i32); }
                                                }
                                            }
                                        }
                                        __av_mem[crate::ix::U((q) as usize)].set_hh_rh(p);
                                        __av_mem[crate::ix::U((contrib_head) as usize)].set_hh_rh(q);
                                        { __goto_1 = 0; continue 'l_dispatch_1; }
                                    }
                                } else {
                                    // §1056
                                    {
                                        { let __v1358 = (((*self.page_so_far.at::<8>(crate::ix::U((1i32) as usize)))).wrapping_add((*self.page_so_far.at::<8>(crate::ix::U((7i32) as usize))))).wrapping_add(__av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int()); self.page_so_far[crate::ix::U((1i32) as usize)] = __v1358; }
                                        { let __v1359 = __av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].int(); self.page_so_far[crate::ix::U((7i32) as usize)] = __v1359; }
                                        { __goto_1 = 2; continue 'l_dispatch_1; }
                                    }
                                }
                            }
                            whatsit_node => {
                                // §1424
                                {
                                    if ((__av_mem[crate::ix::U((p) as usize)].hh_b1() == pic_node) || (__av_mem[crate::ix::U((p) as usize)].hh_b1() == pdf_node)) {
                                        {
                                            { let __v1360 = (((*self.page_so_far.at::<8>(crate::ix::U((1i32) as usize)))).wrapping_add((*self.page_so_far.at::<8>(crate::ix::U((7i32) as usize))))).wrapping_add(__av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int()); self.page_so_far[crate::ix::U((1i32) as usize)] = __v1360; }
                                            { let __v1361 = __av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].int(); self.page_so_far[crate::ix::U((7i32) as usize)] = __v1361; }
                                        }
                                    }
                                    { __goto_1 = 2; continue 'l_dispatch_1; }
                                }
                            }
                            glue_node => {
                                // §1054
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
                                    if (__av_mem[crate::ix::U((p) as usize)].hh_rh() == (268435455i32).wrapping_neg()) {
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
                                // §1062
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
                                    self.flashtex_reg_read((count_base).wrapping_add(n));
                                    self.flashtex_reg_read((scaled_base).wrapping_add(n));
                                    self.flashtex_reg_read((skip_base).wrapping_add(n));
                                    if (__av_mem[crate::ix::U((r) as usize)].hh_b1() != n) {
                                        // §1063
                                        {
                                            q = self.get_node(page_ins_node_size);
                                            { let __v1362 = __av_mem[crate::ix::U((r) as usize)].hh_rh(); __av_mem[crate::ix::U((q) as usize)].set_hh_rh(__v1362); }
                                            __av_mem[crate::ix::U((r) as usize)].set_hh_rh(q);
                                            r = q;
                                            __av_mem[crate::ix::U((r) as usize)].set_hh_b1(n);
                                            __av_mem[crate::ix::U((r) as usize)].set_hh_b0(inserting);
                                            self.ensure_vbox(n);
                                            if (__av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].hh_rh() == (268435455i32).wrapping_neg()) {
                                                __av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].set_int(0i32);
                                            } else {
                                                { let __v1363 = (__av_mem[crate::ix::U(((__av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].hh_rh()).wrapping_add(3i32)) as usize)].int()).wrapping_add(__av_mem[crate::ix::U(((__av_eqtb[crate::ix::U((((box_base).wrapping_add(n)) - 1) as usize)].hh_rh()).wrapping_add(2i32)) as usize)].int()); __av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].set_int(__v1363); }
                                            }
                                            __av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].set_hh_lh((268435455i32).wrapping_neg());
                                            q = __av_eqtb[crate::ix::U((((skip_base).wrapping_add(n)) - 1) as usize)].hh_rh();
                                            if (__av_eqtb[crate::ix::U((((count_base).wrapping_add(n)) - 1) as usize)].int() == 1000i32) {
                                                h = __av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int();
                                            } else {
                                                h = (self.x_over_n(__av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int(), 1000i32)).wrapping_mul(__av_eqtb[crate::ix::U((((count_base).wrapping_add(n)) - 1) as usize)].int());
                                            }
                                            { let __v1364 = (((*self.page_so_far.at::<8>(crate::ix::U((0i32) as usize)))).wrapping_sub(h)).wrapping_sub(__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int()); self.page_so_far[crate::ix::U((0i32) as usize)] = __v1364; }
                                            { let __ix1365 = (2i32).wrapping_add(__av_mem[crate::ix::U((q) as usize)].hh_b0()); let __v1366 = ((*self.page_so_far.at::<8>(crate::ix::U(((2i32).wrapping_add(__av_mem[crate::ix::U((q) as usize)].hh_b0())) as usize)))).wrapping_add(__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].int()); self.page_so_far[crate::ix::U((__ix1365) as usize)] = __v1366; }
                                            { let __v1367 = ((*self.page_so_far.at::<8>(crate::ix::U((6i32) as usize)))).wrapping_add(__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int()); self.page_so_far[crate::ix::U((6i32) as usize)] = __v1367; }
                                            if ((__av_mem[crate::ix::U((q) as usize)].hh_b1() != normal) && (__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int() != 0i32)) {
                                                {
                                                    {
                                                        self.dg_mark();
                                                        if (self.interaction == error_stop_mode) {
                                                        }
                                                        if self.file_line_error_style_p {
                                                            self.print_file_line();
                                                        } else {
                                                            self.print_nl(65544i32);
                                                        }
                                                        self.print(66434i32);
                                                    }
                                                    self.print_esc(65695i32);
                                                    self.print_int(n);
                                                    {
                                                        self.help_ptr = 3i32;
                                                        self.help_line[crate::ix::U((2i32) as usize)] = 66435i32;
                                                        self.help_line[crate::ix::U((1i32) as usize)] = 66436i32;
                                                        self.help_line[crate::ix::U((0i32) as usize)] = 66350i32;
                                                    }
                                                    self.error();
                                                }
                                            }
                                        }
                                    }
                                    // §1062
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
                                                    { let __v1368 = ((*self.page_so_far.at::<8>(crate::ix::U((0i32) as usize)))).wrapping_sub(h); self.page_so_far[crate::ix::U((0i32) as usize)] = __v1368; }
                                                    { let __v1369 = (__av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int()).wrapping_add(__av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int()); __av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].set_int(__v1369); }
                                                }
                                            } else {
                                                // §1064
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
                                                    { let __v1370 = (__av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].int()).wrapping_add(self.best_height_plus_depth); __av_mem[crate::ix::U(((r).wrapping_add(3i32)) as usize)].set_int(__v1370); }
                                                    if (__av_eqtb[crate::ix::U(((7892297i32) - 1) as usize)].int() > 0i32) {
                                                        // §1065
                                                        {
                                                            self.begin_diagnostic();
                                                            self.print_nl(66437i32);
                                                            self.print_int(n);
                                                            self.print(66438i32);
                                                            self.print_scaled(w);
                                                            self.print_char(44i32);
                                                            self.print_scaled(self.best_height_plus_depth);
                                                            self.print(66365i32);
                                                            if (q == (268435455i32).wrapping_neg()) {
                                                                self.print_int((10000i32).wrapping_neg());
                                                            } else {
                                                                if (__av_mem[crate::ix::U((q) as usize)].hh_b0() == penalty_node) {
                                                                    self.print_int(__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int());
                                                                } else {
                                                                    self.print_char(48i32);
                                                                }
                                                            }
                                                            self.end_diagnostic(false);
                                                        }
                                                    }
                                                    // §1064
                                                    if (__av_eqtb[crate::ix::U((((count_base).wrapping_add(n)) - 1) as usize)].int() != 1000i32) {
                                                        self.best_height_plus_depth = (self.x_over_n(self.best_height_plus_depth, 1000i32)).wrapping_mul(__av_eqtb[crate::ix::U((((count_base).wrapping_add(n)) - 1) as usize)].int());
                                                    }
                                                    { let __v1371 = ((*self.page_so_far.at::<8>(crate::ix::U((0i32) as usize)))).wrapping_sub(self.best_height_plus_depth); self.page_so_far[crate::ix::U((0i32) as usize)] = __v1371; }
                                                    __av_mem[crate::ix::U((r) as usize)].set_hh_b0(split_up);
                                                    __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].set_hh_rh(q);
                                                    __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].set_hh_lh(p);
                                                    if (q == (268435455i32).wrapping_neg()) {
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
                                    // §1062
                                    { __goto_1 = 2; continue 'l_dispatch_1; }
                                }
                            }
                            _ => {
                                // §1054
                                self.confusion(66429i32);
                            }
                        }
                        // §1059
                        if (pi < inf_penalty) {
                            {
                                // §1061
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
                                // §1059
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
                                if (__av_eqtb[crate::ix::U(((7892297i32) - 1) as usize)].int() > 0i32) {
                                    // §1060
                                    {
                                        self.begin_diagnostic();
                                        self.print_nl(37i32);
                                        self.print(66361i32);
                                        self.print_totals();
                                        self.print(66432i32);
                                        self.print_scaled((*self.page_so_far.at::<8>(crate::ix::U((0i32) as usize))));
                                        self.print(66364i32);
                                        if (b == awful_bad) {
                                            self.print_char(42i32);
                                        } else {
                                            self.print_int(b);
                                        }
                                        self.print(66365i32);
                                        self.print_int(pi);
                                        self.print(66433i32);
                                        if (c == awful_bad) {
                                            self.print_char(42i32);
                                        } else {
                                            self.print_int(c);
                                        }
                                        if (c <= self.least_page_cost) {
                                            self.print_char(35i32);
                                        }
                                        self.end_diagnostic(false);
                                    }
                                }
                                // §1059
                                if (c <= self.least_page_cost) {
                                    {
                                        self.best_page_break = p;
                                        self.best_size = (*self.page_so_far.at::<8>(crate::ix::U((0i32) as usize)));
                                        self.least_page_cost = c;
                                        r = __av_mem[crate::ix::U((page_ins_head) as usize)].hh_rh();
                                        while (r != page_ins_head) {
                                            {
                                                { let __v1372 = __av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].hh_rh(); __av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].set_hh_lh(__v1372); }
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
                        // §1051
                        if ((__av_mem[crate::ix::U((p) as usize)].hh_b0() < glue_node) || (__av_mem[crate::ix::U((p) as usize)].hh_b0() > kern_node)) {
                            { __goto_1 = 2; continue 'l_dispatch_1; }
                        }
                    }
                    if __goto_1 <= 1 { // L90
                        if (__av_mem[crate::ix::U((p) as usize)].hh_b0() == kern_node) {
                            // §1058
                            q = p;
                        } else {
                            {
                                q = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_lh();
                                { let __ix1373 = (2i32).wrapping_add(__av_mem[crate::ix::U((q) as usize)].hh_b0()); let __v1374 = ((*self.page_so_far.at::<8>(crate::ix::U(((2i32).wrapping_add(__av_mem[crate::ix::U((q) as usize)].hh_b0())) as usize)))).wrapping_add(__av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].int()); self.page_so_far[crate::ix::U((__ix1373) as usize)] = __v1374; }
                                { let __v1375 = ((*self.page_so_far.at::<8>(crate::ix::U((6i32) as usize)))).wrapping_add(__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int()); self.page_so_far[crate::ix::U((6i32) as usize)] = __v1375; }
                                if ((__av_mem[crate::ix::U((q) as usize)].hh_b1() != normal) && (__av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int() != 0i32)) {
                                    {
                                        {
                                            self.dg_mark();
                                            if (self.interaction == error_stop_mode) {
                                            }
                                            if self.file_line_error_style_p {
                                                self.print_file_line();
                                            } else {
                                                self.print_nl(65544i32);
                                            }
                                            self.print(66430i32);
                                        }
                                        {
                                            self.help_ptr = 4i32;
                                            self.help_line[crate::ix::U((3i32) as usize)] = 66431i32;
                                            self.help_line[crate::ix::U((2i32) as usize)] = 66399i32;
                                            self.help_line[crate::ix::U((1i32) as usize)] = 66400i32;
                                            self.help_line[crate::ix::U((0i32) as usize)] = 66350i32;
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
                        { let __v1376 = (((*self.page_so_far.at::<8>(crate::ix::U((1i32) as usize)))).wrapping_add((*self.page_so_far.at::<8>(crate::ix::U((7i32) as usize))))).wrapping_add(__av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int()); self.page_so_far[crate::ix::U((1i32) as usize)] = __v1376; }
                        self.page_so_far[crate::ix::U((7i32) as usize)] = 0i32;
                    }
                    if __goto_1 <= 2 { // L80
                        // §1051
                        if ((*self.page_so_far.at::<8>(crate::ix::U((7i32) as usize))) > self.page_max_depth) {
                            // §1057
                            {
                                { let __v1377 = (((*self.page_so_far.at::<8>(crate::ix::U((1i32) as usize)))).wrapping_add((*self.page_so_far.at::<8>(crate::ix::U((7i32) as usize))))).wrapping_sub(self.page_max_depth); self.page_so_far[crate::ix::U((1i32) as usize)] = __v1377; }
                                { let __v1378 = self.page_max_depth; self.page_so_far[crate::ix::U((7i32) as usize)] = __v1378; }
                            }
                        }
                        // §1052
                        { let __ix1379 = self.page_tail; __av_mem[crate::ix::U((__ix1379) as usize)].set_hh_rh(p); }
                        self.page_tail = p;
                        { let __v1380 = __av_mem[crate::ix::U((p) as usize)].hh_rh(); __av_mem[crate::ix::U((contrib_head) as usize)].set_hh_rh(__v1380); }
                        __av_mem[crate::ix::U((p) as usize)].set_hh_rh((268435455i32).wrapping_neg());
                        { __goto_1 = 4; continue 'l_dispatch_1; }
                    }
                    if __goto_1 <= 3 { // done1
                        // §1051
                        { let __v1381 = __av_mem[crate::ix::U((p) as usize)].hh_rh(); __av_mem[crate::ix::U((contrib_head) as usize)].set_hh_rh(__v1381); }
                        // §1053
                        __av_mem[crate::ix::U((p) as usize)].set_hh_rh((268435455i32).wrapping_neg());
                        if (__av_eqtb[crate::ix::U(((7892332i32) - 1) as usize)].int() > 0i32) {
                            {
                                if ((*self.disc_ptr.at::<3>(crate::ix::U(((last_box_code) - 1) as usize))) == (268435455i32).wrapping_neg()) {
                                    self.disc_ptr[crate::ix::U(((last_box_code) - 1) as usize)] = p;
                                } else {
                                    { let __ix1382 = (*self.disc_ptr.at::<3>(crate::ix::U(((copy_code) - 1) as usize))); __av_mem[crate::ix::U((__ix1382) as usize)].set_hh_rh(p); }
                                }
                                self.disc_ptr[crate::ix::U(((copy_code) - 1) as usize)] = p;
                            }
                        } else {
                            self.flush_node_list(p);
                        }
                    }
                    if __goto_1 <= 4 { // done
                        // §1051
                    }
                    break 'l_dispatch_1;
                }
                if (__av_mem[crate::ix::U((contrib_head) as usize)].hh_rh() == (268435455i32).wrapping_neg()) { break; }
            }
            // §1049
            if (self.nest_ptr == 0i32) {
                self.cur_list.tail_field = contrib_head;
            } else {
                self.nest[crate::ix::U((0i32) as usize)].tail_field = contrib_head;
            }
        }
        // §1048
    }

    /// @<Declare act...
    // §1097
    pub fn app_space(&mut self) {
        let mut q: halfword = 0; // §1097
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<9606998>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if ((self.cur_list.aux_field.hh_lh() >= 2000i32) && (__av_eqtb[crate::ix::U(((1205777i32) - 1) as usize)].hh_rh() != zero_glue)) {
            q = self.new_param_glue(xspace_skip_code);
        } else {
            {
                if (__av_eqtb[crate::ix::U(((1205776i32) - 1) as usize)].hh_rh() != zero_glue) {
                    self.main_p = __av_eqtb[crate::ix::U(((1205776i32) - 1) as usize)].hh_rh();
                } else {
                    // §1096
                    {
                        self.main_p = (*self.font_glue.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U(((cur_font_loc) - 1) as usize)].hh_rh()) as usize)));
                        if (self.main_p == (268435455i32).wrapping_neg()) {
                            {
                                self.main_p = self.new_spec(zero_glue);
                                self.main_k = ((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U(((cur_font_loc) - 1) as usize)].hh_rh()) as usize)))).wrapping_add(2i32);
                                { let __ix1383 = (self.main_p).wrapping_add(1i32); let __v1384 = (*self.font_info.at::<8000001>(crate::ix::U((self.main_k) as usize))).int(); __av_mem[crate::ix::U((__ix1383) as usize)].set_int(__v1384); }
                                { let __ix1385 = (self.main_p).wrapping_add(2i32); let __v1386 = (*self.font_info.at::<8000001>(crate::ix::U(((self.main_k).wrapping_add(1i32)) as usize))).int(); __av_mem[crate::ix::U((__ix1385) as usize)].set_int(__v1386); }
                                { let __ix1387 = (self.main_p).wrapping_add(3i32); let __v1388 = (*self.font_info.at::<8000001>(crate::ix::U(((self.main_k).wrapping_add(2i32)) as usize))).int(); __av_mem[crate::ix::U((__ix1387) as usize)].set_int(__v1388); }
                                { let __ix1389 = __av_eqtb[crate::ix::U(((cur_font_loc) - 1) as usize)].hh_rh(); let __v1390 = self.main_p; self.font_glue[crate::ix::U((__ix1389) as usize)] = __v1390; }
                            }
                        }
                    }
                }
                // §1097
                self.main_p = self.new_spec(self.main_p);
                // §1098
                if (self.cur_list.aux_field.hh_lh() >= 2000i32) {
                    { let __ix1391 = (self.main_p).wrapping_add(1i32); let __v1392 = (__av_mem[crate::ix::U(((self.main_p).wrapping_add(1i32)) as usize)].int()).wrapping_add((*self.font_info.at::<8000001>(crate::ix::U(((extra_space_code).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U(((cur_font_loc) - 1) as usize)].hh_rh()) as usize))))) as usize))).int()); __av_mem[crate::ix::U((__ix1391) as usize)].set_int(__v1392); }
                }
                { let __ix1393 = (self.main_p).wrapping_add(2i32); let __v1394 = self.xn_over_d(__av_mem[crate::ix::U(((self.main_p).wrapping_add(2i32)) as usize)].int(), self.cur_list.aux_field.hh_lh(), 1000i32); __av_mem[crate::ix::U((__ix1393) as usize)].set_int(__v1394); }
                { let __ix1395 = (self.main_p).wrapping_add(3i32); let __v1396 = self.xn_over_d(__av_mem[crate::ix::U(((self.main_p).wrapping_add(3i32)) as usize)].int(), 1000i32, self.cur_list.aux_field.hh_lh()); __av_mem[crate::ix::U((__ix1395) as usize)].set_int(__v1396); }
                // §1097
                q = self.new_glue(self.main_p);
                { let __ix1397 = self.main_p; __av_mem[crate::ix::U((__ix1397) as usize)].set_hh_rh((268435455i32).wrapping_neg()); }
            }
        }
        { let __ix1398 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1398) as usize)].set_hh_rh(q); }
        self.cur_list.tail_field = q;
    }

    /// @<Declare action...
    // §1101
    pub fn insert_dollar_sign(&mut self) {
        self.back_input();
        self.cur_tok = 6291492i32;
        {
            self.dg_mark();
            if (self.interaction == error_stop_mode) {
            }
            if self.file_line_error_style_p {
                self.print_file_line();
            } else {
                self.print_nl(65544i32);
            }
            self.print(66452i32);
        }
        {
            self.help_ptr = 2i32;
            self.help_line[crate::ix::U((1i32) as usize)] = 66453i32;
            self.help_line[crate::ix::U((0i32) as usize)] = 66454i32;
        }
        self.ins_error();
    }

    /// The ``you_cant`' procedure prints a line saying that the current command
    /// is illegal in the current mode; it identifies these things symbolically.
    /// @<Declare action...
    // §1103
    pub fn you_cant(&mut self) {
        {
            self.dg_mark();
            if (self.interaction == error_stop_mode) {
            }
            if self.file_line_error_style_p {
                self.print_file_line();
            } else {
                self.print_nl(65544i32);
            }
            self.print(66034i32);
        }
        self.print_cmd_chr(self.cur_cmd, self.cur_chr);
        self.print_in_mode(self.cur_list.mode_field);
    }

    /// @<Declare act...
    // §1104
    pub fn report_illegal_case(&mut self) {
        self.you_cant();
        {
            self.help_ptr = 4i32;
            self.help_line[crate::ix::U((3i32) as usize)] = 66455i32;
            self.help_line[crate::ix::U((2i32) as usize)] = 66456i32;
            self.help_line[crate::ix::U((1i32) as usize)] = 66457i32;
            self.help_line[crate::ix::U((0i32) as usize)] = 66458i32;
        }
        self.error();
    }

    /// Some operations are allowed only in privileged modes, i.e., in cases
    /// that `mode>0`. The `privileged` function is used to detect violations
    /// of this rule; it issues an error message and returns `false` if the
    /// current `mode` is negative.
    /// @<Declare act...
    // §1105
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
    // §1108
    pub fn its_all_over(&mut self) -> bool {
        let mut its_all_over: bool = false;
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<9606998>();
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
                        { let __ix1399 = self.cur_list.tail_field; let __v1400 = self.new_null_box(); __av_mem[crate::ix::U((__ix1399) as usize)].set_hh_rh(__v1400); }
                        self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                    }
                    { let __ix1401 = (self.cur_list.tail_field).wrapping_add(1i32); let __v1402 = __av_eqtb[crate::ix::U(((9006723i32) - 1) as usize)].int(); __av_mem[crate::ix::U((__ix1401) as usize)].set_int(__v1402); }
                    {
                        { let __ix1403 = self.cur_list.tail_field; let __v1404 = self.new_glue(fill_glue); __av_mem[crate::ix::U((__ix1403) as usize)].set_hh_rh(__v1404); }
                        self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                    }
                    {
                        { let __ix1405 = self.cur_list.tail_field; let __v1406 = self.new_penalty((1073741824i32).wrapping_neg()); __av_mem[crate::ix::U((__ix1405) as usize)].set_hh_rh(__v1406); }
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
    // §1114
    pub fn append_glue(&mut self) {
        let mut s: small_number = 0; // §1114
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
            { let __ix1407 = self.cur_list.tail_field; let __v1408 = self.new_glue(self.cur_val); __av_mem[crate::ix::U((__ix1407) as usize)].set_hh_rh(__v1408); }
            self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
        }
        if (s >= skip_code) {
            {
                { let __ix1409 = self.cur_val; let __v1410 = (__av_mem[crate::ix::U((self.cur_val) as usize)].hh_rh()).wrapping_sub(1i32); __av_mem[crate::ix::U((__ix1409) as usize)].set_hh_rh(__v1410); }
                if (s > skip_code) {
                    { let __ix1411 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1411) as usize)].set_hh_b1(mu_glue); }
                }
            }
        }
    }

    /// @<Declare act...
    // §1115
    pub fn append_kern(&mut self) {
        let mut s: quarterword = 0; // §1115
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        s = self.cur_chr;
        self.scan_dimen((s == mu_glue), false, false);
        {
            { let __ix1412 = self.cur_list.tail_field; let __v1413 = self.new_kern(self.cur_val); __av_mem[crate::ix::U((__ix1412) as usize)].set_hh_rh(__v1413); }
            self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
        }
        { let __ix1414 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1414) as usize)].set_hh_b1(s); }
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
    // §1118
    pub fn off_save(&mut self) {
        let mut p: halfword = 0; // §1118
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if (self.cur_group == bottom_level) {
            // §1120
            {
                {
                    self.dg_mark();
                    if (self.interaction == error_stop_mode) {
                    }
                    if self.file_line_error_style_p {
                        self.print_file_line();
                    } else {
                        self.print_nl(65544i32);
                    }
                    self.print(66168i32);
                }
                self.print_cmd_chr(self.cur_cmd, self.cur_chr);
                {
                    self.help_ptr = 1i32;
                    self.help_line[crate::ix::U((0i32) as usize)] = 66476i32;
                }
                self.error();
            }
        } else {
            // §1118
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
                        self.print_nl(65544i32);
                    }
                    self.print(65958i32);
                }
                // §1119
                match self.cur_group {
                    semi_simple_group => {
                        {
                            __av_mem[crate::ix::U((p) as usize)].set_hh_lh(34749083i32);
                            self.print_esc(65831i32);
                        }
                    }
                    math_shift_group => {
                        {
                            __av_mem[crate::ix::U((p) as usize)].set_hh_lh(6291492i32);
                            self.print_char(36i32);
                        }
                    }
                    math_left_group => {
                        {
                            __av_mem[crate::ix::U((p) as usize)].set_hh_lh(34749084i32);
                            { let __v1415 = self.get_avail(); __av_mem[crate::ix::U((p) as usize)].set_hh_rh(__v1415); }
                            p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                            __av_mem[crate::ix::U((p) as usize)].set_hh_lh(25165870i32);
                            self.print_esc(66475i32);
                        }
                    }
                    _ => {
                        {
                            __av_mem[crate::ix::U((p) as usize)].set_hh_lh(4194429i32);
                            self.print_char(125i32);
                        }
                    }
                }
                // §1118
                self.print(65959i32);
                self.begin_token_list(__av_mem[crate::ix::U((temp_head) as usize)].hh_rh(), inserted);
                {
                    self.help_ptr = 5i32;
                    self.help_line[crate::ix::U((4i32) as usize)] = 66470i32;
                    self.help_line[crate::ix::U((3i32) as usize)] = 66471i32;
                    self.help_line[crate::ix::U((2i32) as usize)] = 66472i32;
                    self.help_line[crate::ix::U((1i32) as usize)] = 66473i32;
                    self.help_line[crate::ix::U((0i32) as usize)] = 66474i32;
                }
                self.error();
            }
        }
    }

    /// @<Declare act...
    // §1123
    pub fn extra_right_brace(&mut self) {
        {
            self.dg_mark();
            if (self.interaction == error_stop_mode) {
            }
            if self.file_line_error_style_p {
                self.print_file_line();
            } else {
                self.print_nl(65544i32);
            }
            self.print(66481i32);
        }
        match self.cur_group {
            semi_simple_group => {
                self.print_esc(65831i32);
            }
            math_shift_group => {
                self.print_char(36i32);
            }
            math_left_group => {
                self.print_esc(66287i32);
            }
            _ => {}
        }
        {
            self.help_ptr = 5i32;
            self.help_line[crate::ix::U((4i32) as usize)] = 66482i32;
            self.help_line[crate::ix::U((3i32) as usize)] = 66483i32;
            self.help_line[crate::ix::U((2i32) as usize)] = 66484i32;
            self.help_line[crate::ix::U((1i32) as usize)] = 66485i32;
            self.help_line[crate::ix::U((0i32) as usize)] = 66486i32;
        }
        self.error();
        self.align_state = (self.align_state).wrapping_add(1i32);
    }

    /// Here is where we clear the parameters that are supposed to revert to their
    /// default values after every paragraph and when internal vertical mode is entered.
    /// @<Declare act...
    // §1124
    pub fn normal_paragraph(&mut self) {
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<9606998>();
        if (__av_eqtb[crate::ix::U(((7892283i32) - 1) as usize)].int() != 0i32) {
            self.eq_word_define(7892283i32, 0i32);
        }
        if (__av_eqtb[crate::ix::U(((9006737i32) - 1) as usize)].int() != 0i32) {
            self.eq_word_define(9006737i32, 0i32);
        }
        if (__av_eqtb[crate::ix::U(((7892305i32) - 1) as usize)].int() != 1i32) {
            self.eq_word_define(7892305i32, 1i32);
        }
        if (__av_eqtb[crate::ix::U(((par_shape_loc) - 1) as usize)].hh_rh() != (268435455i32).wrapping_neg()) {
            self.eq_define(par_shape_loc, shape_ref, (268435455i32).wrapping_neg());
        }
        if (__av_eqtb[crate::ix::U(((inter_line_penalties_loc) - 1) as usize)].hh_rh() != (268435455i32).wrapping_neg()) {
            self.eq_define(inter_line_penalties_loc, shape_ref, (268435455i32).wrapping_neg());
        }
    }

    /// The `box_end` procedure does the right thing with `cur_box`, if
    /// `box_context` represents the context as explained above.
    /// @<Declare act...
    // §1129
    pub fn box_end(&mut self, mut box_context: i32) {
        let mut p: halfword = 0; // §1129
        let mut a: small_number = 0; // §1129
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if (box_context < box_flag) {
            // §1130
            {
                if (self.cur_box != (268435455i32).wrapping_neg()) {
                    {
                        { let __ix1416 = (self.cur_box).wrapping_add(4i32); __av_mem[crate::ix::U((__ix1416) as usize)].set_int(box_context); }
                        if ((self.cur_list.mode_field).wrapping_abs() == vmode) {
                            {
                                if (self.pre_adjust_tail != (268435455i32).wrapping_neg()) {
                                    {
                                        if (pre_adjust_head != self.pre_adjust_tail) {
                                            {
                                                { let __ix1417 = self.cur_list.tail_field; let __v1418 = __av_mem[crate::ix::U((pre_adjust_head) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1417) as usize)].set_hh_rh(__v1418); }
                                                self.cur_list.tail_field = self.pre_adjust_tail;
                                            }
                                        }
                                        self.pre_adjust_tail = (268435455i32).wrapping_neg();
                                    }
                                }
                                self.append_to_vlist(self.cur_box);
                                if (self.adjust_tail != (268435455i32).wrapping_neg()) {
                                    {
                                        if (adjust_head != self.adjust_tail) {
                                            {
                                                { let __ix1419 = self.cur_list.tail_field; let __v1420 = __av_mem[crate::ix::U((adjust_head) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1419) as usize)].set_hh_rh(__v1420); }
                                                self.cur_list.tail_field = self.adjust_tail;
                                            }
                                        }
                                        self.adjust_tail = (268435455i32).wrapping_neg();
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
                                        { let __v1421 = self.cur_box; __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_hh_lh(__v1421); }
                                        self.cur_box = p;
                                    }
                                }
                                { let __ix1422 = self.cur_list.tail_field; let __v1423 = self.cur_box; __av_mem[crate::ix::U((__ix1422) as usize)].set_hh_rh(__v1423); }
                                self.cur_list.tail_field = self.cur_box;
                            }
                        }
                    }
                }
            }
        } else {
            // §1129
            if (box_context < ship_out_flag) {
                // §1131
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
                // §1129
                if (self.cur_box != (268435455i32).wrapping_neg()) {
                    if (box_context > ship_out_flag) {
                        // §1132
                        {
                            // §438
                            loop {
                                self.get_x_token();
                                if ((self.cur_cmd != spacer) && (self.cur_cmd != relax)) { break; }
                            }
                            // §1132
                            if (((self.cur_cmd == hskip) && ((self.cur_list.mode_field).wrapping_abs() != vmode)) || ((self.cur_cmd == vskip) && ((self.cur_list.mode_field).wrapping_abs() == vmode))) {
                                {
                                    self.append_glue();
                                    { let __ix1424 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1424) as usize)].set_hh_b1((box_context).wrapping_sub(1073807261i32)); }
                                    { let __ix1425 = (self.cur_list.tail_field).wrapping_add(1i32); let __v1426 = self.cur_box; __av_mem[crate::ix::U((__ix1425) as usize)].set_hh_rh(__v1426); }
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
                                            self.print_nl(65544i32);
                                        }
                                        self.print(66499i32);
                                    }
                                    {
                                        self.help_ptr = 3i32;
                                        self.help_line[crate::ix::U((2i32) as usize)] = 66500i32;
                                        self.help_line[crate::ix::U((1i32) as usize)] = 66501i32;
                                        self.help_line[crate::ix::U((0i32) as usize)] = 66502i32;
                                    }
                                    self.back_error();
                                    self.flush_node_list(self.cur_box);
                                }
                            }
                        }
                    } else {
                        // §1129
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
    // §1133
    pub fn begin_box(&mut self, mut box_context: i32) {
        let mut p: halfword = 0; // §1133
        let mut q: halfword = 0; // §1133
        let mut r: halfword = 0; // §1133
        let mut fm: bool = false; // §1133
        let mut tx: halfword = 0; // §1133
        let mut m: quarterword = 0; // §1133
        let mut k: halfword = 0; // §1133
        let mut n: halfword = 0; // §1133
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<9606998>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            match self.cur_chr {
                box_code => {
                    {
                        self.scan_register_num();
                        if (self.cur_val < 256i32) {
                            self.cur_box = __av_eqtb[crate::ix::U((((box_base).wrapping_add(self.cur_val)) - 1) as usize)].hh_rh();
                        } else {
                            {
                                self.find_sa_element(box_val, self.cur_val, false);
                                if (self.cur_ptr == (268435455i32).wrapping_neg()) {
                                    self.cur_box = (268435455i32).wrapping_neg();
                                } else {
                                    self.cur_box = __av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(1i32)) as usize)].hh_rh();
                                }
                            }
                        }
                        if (self.cur_val < 256i32) {
                            { let __ix1427 = (box_base).wrapping_add(self.cur_val); __av_eqtb[crate::ix::U(((__ix1427) - 1) as usize)].set_hh_rh((268435455i32).wrapping_neg()); }
                        } else {
                            {
                                self.find_sa_element(box_val, self.cur_val, false);
                                if (self.cur_ptr != (268435455i32).wrapping_neg()) {
                                    {
                                        { let __ix1428 = (self.cur_ptr).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1428) as usize)].set_hh_rh((268435455i32).wrapping_neg()); }
                                        { let __ix1429 = (self.cur_ptr).wrapping_add(1i32); let __v1430 = (__av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(1i32)) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1429) as usize)].set_hh_lh(__v1430); }
                                        self.delete_sa_ref(self.cur_ptr);
                                    }
                                }
                            }
                        }
                    }
                }
                copy_code => {
                    {
                        self.scan_register_num();
                        if (self.cur_val < 256i32) {
                            q = __av_eqtb[crate::ix::U((((box_base).wrapping_add(self.cur_val)) - 1) as usize)].hh_rh();
                        } else {
                            {
                                self.find_sa_element(box_val, self.cur_val, false);
                                if (self.cur_ptr == (268435455i32).wrapping_neg()) {
                                    q = (268435455i32).wrapping_neg();
                                } else {
                                    q = __av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(1i32)) as usize)].hh_rh();
                                }
                            }
                        }
                        self.cur_box = self.copy_node_list(q);
                    }
                }
                last_box_code => {
                    // §1134
                    {
                        self.cur_box = (268435455i32).wrapping_neg();
                        if ((self.cur_list.mode_field).wrapping_abs() == mmode) {
                            {
                                self.you_cant();
                                {
                                    self.help_ptr = 1i32;
                                    self.help_line[crate::ix::U((0i32) as usize)] = 66504i32;
                                }
                                self.error();
                            }
                        } else {
                            if ((self.cur_list.mode_field == vmode) && (self.cur_list.head_field == self.cur_list.tail_field)) {
                                {
                                    self.you_cant();
                                    {
                                        self.help_ptr = 2i32;
                                        self.help_line[crate::ix::U((1i32) as usize)] = 66505i32;
                                        self.help_line[crate::ix::U((0i32) as usize)] = 66506i32;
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
                                                // §1135
                                                {
                                                    q = self.cur_list.head_field;
                                                    p = (268435455i32).wrapping_neg();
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
                                                    __av_mem[crate::ix::U((tx) as usize)].set_hh_rh((268435455i32).wrapping_neg());
                                                    if (q == (268435455i32).wrapping_neg()) {
                                                        if fm {
                                                            self.confusion(66503i32);
                                                        } else {
                                                            self.cur_list.tail_field = p;
                                                        }
                                                    } else {
                                                        if fm {
                                                            {
                                                                self.cur_list.tail_field = r;
                                                                __av_mem[crate::ix::U((r) as usize)].set_hh_rh((268435455i32).wrapping_neg());
                                                                self.flush_node_list(p);
                                                            }
                                                        }
                                                    }
                                                    self.cur_box = tx;
                                                    { let __ix1431 = (self.cur_box).wrapping_add(4i32); __av_mem[crate::ix::U((__ix1431) as usize)].set_int(0i32); }
                                                }
                                            }
                                        }
                                    }
                                    // §1134
                                }
                            }
                        }
                    }
                }
                vsplit_code => {
                    // §1136
                    {
                        self.scan_register_num();
                        n = self.cur_val;
                        if (!self.scan_keyword(66251i32)) {
                            {
                                {
                                    self.dg_mark();
                                    if (self.interaction == error_stop_mode) {
                                    }
                                    if self.file_line_error_style_p {
                                        self.print_file_line();
                                    } else {
                                        self.print_nl(65544i32);
                                    }
                                    self.print(66507i32);
                                }
                                {
                                    self.help_ptr = 2i32;
                                    self.help_line[crate::ix::U((1i32) as usize)] = 66508i32;
                                    self.help_line[crate::ix::U((0i32) as usize)] = 66509i32;
                                }
                                self.error();
                            }
                        }
                        self.scan_dimen(false, false, false);
                        self.cur_box = self.vsplit(n, self.cur_val);
                    }
                }
                _ => {
                    // §1137
                    {
                        k = (self.cur_chr).wrapping_sub(4i32);
                        { let __ix1432 = (self.save_ptr).wrapping_add(0i32); self.save_stack[crate::ix::U((__ix1432) as usize)].set_int(box_context); }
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
                                self.cur_list.aux_field.set_int((65536000i32).wrapping_neg());
                                if (__av_eqtb[crate::ix::U(((every_vbox_loc) - 1) as usize)].hh_rh() != (268435455i32).wrapping_neg()) {
                                    self.begin_token_list(__av_eqtb[crate::ix::U(((every_vbox_loc) - 1) as usize)].hh_rh(), every_vbox_text);
                                }
                            }
                        } else {
                            {
                                self.cur_list.aux_field.set_hh_lh(1000i32);
                                if (__av_eqtb[crate::ix::U(((every_hbox_loc) - 1) as usize)].hh_rh() != (268435455i32).wrapping_neg()) {
                                    self.begin_token_list(__av_eqtb[crate::ix::U(((every_hbox_loc) - 1) as usize)].hh_rh(), every_hbox_text);
                                }
                            }
                        }
                        break 'l_exit_f;
                    }
                }
            }
            // §1133
            self.box_end(box_context);
        }
    }

    /// @<Declare act...
    // §1138
    pub fn scan_box(&mut self, mut box_context: i32) {
        // §438
        loop {
            self.get_x_token();
            if ((self.cur_cmd != spacer) && (self.cur_cmd != relax)) { break; }
        }
        // §1138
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
                            self.print_nl(65544i32);
                        }
                        self.print(66510i32);
                    }
                    {
                        self.help_ptr = 3i32;
                        self.help_line[crate::ix::U((2i32) as usize)] = 66511i32;
                        self.help_line[crate::ix::U((1i32) as usize)] = 66512i32;
                        self.help_line[crate::ix::U((0i32) as usize)] = 66513i32;
                    }
                    self.back_error();
                }
            }
        }
    }

    /// @<Declare action...
    // §1140
    pub fn package(&mut self, mut c: small_number) {
        let mut h: scaled = 0; // §1140
        let mut p: halfword = 0; // §1140
        let mut d: scaled = 0; // §1140
        let mut u: i32 = 0; // §1140
        let mut v: i32 = 0; // §1140
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<9606998>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        d = __av_eqtb[crate::ix::U(((9006727i32) - 1) as usize)].int();
        u = __av_eqtb[crate::ix::U(((7892341i32) - 1) as usize)].int();
        self.unsave();
        self.save_ptr = (self.save_ptr).wrapping_sub(3i32);
        v = __av_eqtb[crate::ix::U(((7892341i32) - 1) as usize)].int();
        __av_eqtb[crate::ix::U(((7892341i32) - 1) as usize)].set_int(u);
        if (self.cur_list.mode_field == (105i32).wrapping_neg()) {
            self.cur_box = self.hpack(__av_mem[crate::ix::U((self.cur_list.head_field) as usize)].hh_rh(), (*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_add(2i32)) as usize))).int(), (*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_add(1i32)) as usize))).int());
        } else {
            {
                self.cur_box = self.vpackage(__av_mem[crate::ix::U((self.cur_list.head_field) as usize)].hh_rh(), (*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_add(2i32)) as usize))).int(), (*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_add(1i32)) as usize))).int(), d);
                if (c == vtop_code) {
                    // §1141
                    {
                        h = 0i32;
                        p = __av_mem[crate::ix::U(((self.cur_box).wrapping_add(5i32)) as usize)].hh_rh();
                        if (p != (268435455i32).wrapping_neg()) {
                            if (__av_mem[crate::ix::U((p) as usize)].hh_b0() <= rule_node) {
                                h = __av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int();
                            }
                        }
                        { let __ix1433 = (self.cur_box).wrapping_add(2i32); let __v1434 = ((__av_mem[crate::ix::U(((self.cur_box).wrapping_add(2i32)) as usize)].int()).wrapping_sub(h)).wrapping_add(__av_mem[crate::ix::U(((self.cur_box).wrapping_add(3i32)) as usize)].int()); __av_mem[crate::ix::U((__ix1433) as usize)].set_int(__v1434); }
                        { let __ix1435 = (self.cur_box).wrapping_add(3i32); __av_mem[crate::ix::U((__ix1435) as usize)].set_int(h); }
                    }
                }
            }
        }
        // §1140
        __av_eqtb[crate::ix::U(((7892341i32) - 1) as usize)].set_int(v);
        self.pop_nest();
        self.box_end((*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_add(0i32)) as usize))).int());
    }

    /// @<Declare act...
    // §1145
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
    // §1145
    pub fn new_graf(&mut self, mut indented: bool) {
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<9606998>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        self.cur_list.pg_field = 0i32;
        if ((self.cur_list.mode_field == vmode) || (self.cur_list.head_field != self.cur_list.tail_field)) {
            {
                { let __ix1436 = self.cur_list.tail_field; let __v1437 = self.new_param_glue(par_skip_code); __av_mem[crate::ix::U((__ix1436) as usize)].set_hh_rh(__v1437); }
                self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
            }
        }
        self.push_nest();
        self.cur_list.mode_field = hmode;
        self.cur_list.aux_field.set_hh_lh(1000i32);
        if (__av_eqtb[crate::ix::U(((7892314i32) - 1) as usize)].int() <= 0i32) {
            self.cur_lang = 0i32;
        } else {
            if (__av_eqtb[crate::ix::U(((7892314i32) - 1) as usize)].int() > biggest_lang) {
                self.cur_lang = 0i32;
            } else {
                self.cur_lang = __av_eqtb[crate::ix::U(((7892314i32) - 1) as usize)].int();
            }
        }
        { let __v1438 = self.cur_lang; self.cur_list.aux_field.set_hh_rh(__v1438); }
        self.cur_list.pg_field = ((((self.norm_min(__av_eqtb[crate::ix::U(((7892315i32) - 1) as usize)].int())).wrapping_mul(64i32)).wrapping_add(self.norm_min(__av_eqtb[crate::ix::U(((7892316i32) - 1) as usize)].int()))).wrapping_mul(65536i32)).wrapping_add(self.cur_lang);
        if indented {
            {
                self.cur_list.tail_field = self.new_null_box();
                { let __ix1439 = self.cur_list.head_field; let __v1440 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1439) as usize)].set_hh_rh(__v1440); }
                { let __ix1441 = (self.cur_list.tail_field).wrapping_add(1i32); let __v1442 = __av_eqtb[crate::ix::U(((9006720i32) - 1) as usize)].int(); __av_mem[crate::ix::U((__ix1441) as usize)].set_int(__v1442); }
            }
        }
        if (__av_eqtb[crate::ix::U(((every_par_loc) - 1) as usize)].hh_rh() != (268435455i32).wrapping_neg()) {
            self.begin_token_list(__av_eqtb[crate::ix::U(((every_par_loc) - 1) as usize)].hh_rh(), every_par_text);
        }
        if (self.nest_ptr == 1i32) {
            self.build_page();
        }
    }

    /// @<Declare act...
    // §1147
    pub fn indent_in_hmode(&mut self) {
        let mut p: halfword = 0; // §1147
        let mut q: halfword = 0; // §1147
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<9606998>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if (self.cur_chr > 0i32) {
            {
                p = self.new_null_box();
                { let __v1443 = __av_eqtb[crate::ix::U(((9006720i32) - 1) as usize)].int(); __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_int(__v1443); }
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
                    { let __ix1444 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1444) as usize)].set_hh_rh(p); }
                    self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                }
            }
        }
    }

    /// @<Declare act...
    // §1149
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
                            self.print_nl(65544i32);
                        }
                        self.print(66034i32);
                    }
                    self.print_esc(65836i32);
                    self.print(66516i32);
                    {
                        self.help_ptr = 2i32;
                        self.help_line[crate::ix::U((1i32) as usize)] = 66517i32;
                        self.help_line[crate::ix::U((0i32) as usize)] = 66518i32;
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
    // §1150
    pub fn end_graf(&mut self) {
        if (self.cur_list.mode_field == hmode) {
            {
                if (self.cur_list.head_field == self.cur_list.tail_field) {
                    self.pop_nest();
                } else {
                    self.line_break(false);
                }
                if (self.cur_list.eTeX_aux_field != (268435455i32).wrapping_neg()) {
                    {
                        self.flush_list(self.cur_list.eTeX_aux_field);
                        self.cur_list.eTeX_aux_field = (268435455i32).wrapping_neg();
                    }
                }
                self.normal_paragraph();
                self.error_count = 0i32;
            }
        }
    }

    /// @<Declare act...
    // §1153
    pub fn begin_insert_or_adjust(&mut self) {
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
                                self.print_nl(65544i32);
                            }
                            self.print(66519i32);
                        }
                        self.print_esc(65618i32);
                        self.print_int(255i32);
                        {
                            self.help_ptr = 1i32;
                            self.help_line[crate::ix::U((0i32) as usize)] = 66520i32;
                        }
                        self.error();
                        self.cur_val = 0i32;
                    }
                }
            }
        }
        { let __ix1445 = (self.save_ptr).wrapping_add(0i32); let __v1446 = self.cur_val; self.save_stack[crate::ix::U((__ix1445) as usize)].set_int(__v1446); }
        if ((self.cur_cmd == vadjust) && self.scan_keyword(66521i32)) {
            { let __ix1447 = (self.save_ptr).wrapping_add(1i32); self.save_stack[crate::ix::U((__ix1447) as usize)].set_int(1i32); }
        } else {
            { let __ix1448 = (self.save_ptr).wrapping_add(1i32); self.save_stack[crate::ix::U((__ix1448) as usize)].set_int(0i32); }
        }
        self.save_ptr = (self.save_ptr).wrapping_add(2i32);
        self.new_save_level(insert_group);
        self.scan_left_brace();
        self.normal_paragraph();
        self.push_nest();
        self.cur_list.mode_field = (1i32).wrapping_neg();
        self.cur_list.aux_field.set_int((65536000i32).wrapping_neg());
    }

    /// @<Declare act...
    // §1155
    pub fn make_mark(&mut self) {
        let mut p: halfword = 0; // §1155
        let mut c: halfword = 0; // §1155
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
        { let __v1449 = self.def_ref; __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_hh_rh(__v1449); }
        { let __ix1450 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1450) as usize)].set_hh_rh(p); }
        self.cur_list.tail_field = p;
    }

    /// @<Declare action...
    // §1157
    pub fn append_penalty(&mut self) {
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        self.scan_int();
        {
            { let __ix1451 = self.cur_list.tail_field; let __v1452 = self.new_penalty(self.cur_val); __av_mem[crate::ix::U((__ix1451) as usize)].set_hh_rh(__v1452); }
            self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
        }
        if (self.cur_list.mode_field == vmode) {
            self.build_page();
        }
    }

    /// When `delete_last` is called, `cur_chr` is the `type` of node that
    /// will be deleted, if present.
    /// @<Declare action...
    // §1159
    pub fn delete_last(&mut self) {
        let mut p: halfword = 0; // §1159
        let mut q: halfword = 0; // §1159
        let mut r: halfword = 0; // §1159
        let mut fm: bool = false; // §1159
        let mut tx: halfword = 0; // §1159
        let mut m: quarterword = 0; // §1159
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            if ((self.cur_list.mode_field == vmode) && (self.cur_list.tail_field == self.cur_list.head_field)) {
                // §1160
                {
                    if ((self.cur_chr != glue_node) || (self.last_glue != max_halfword)) {
                        {
                            self.you_cant();
                            {
                                self.help_ptr = 2i32;
                                self.help_line[crate::ix::U((1i32) as usize)] = 66505i32;
                                self.help_line[crate::ix::U((0i32) as usize)] = 66522i32;
                            }
                            if (self.cur_chr == kern_node) {
                                self.help_line[crate::ix::U((0i32) as usize)] = 66523i32;
                            } else {
                                if (self.cur_chr != glue_node) {
                                    self.help_line[crate::ix::U((0i32) as usize)] = 66524i32;
                                }
                            }
                            self.error();
                        }
                    }
                }
            } else {
                // §1159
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
                                p = (268435455i32).wrapping_neg();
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
                                __av_mem[crate::ix::U((tx) as usize)].set_hh_rh((268435455i32).wrapping_neg());
                                if (q == (268435455i32).wrapping_neg()) {
                                    if fm {
                                        self.confusion(66503i32);
                                    } else {
                                        self.cur_list.tail_field = p;
                                    }
                                } else {
                                    if fm {
                                        {
                                            self.cur_list.tail_field = r;
                                            __av_mem[crate::ix::U((r) as usize)].set_hh_rh((268435455i32).wrapping_neg());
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
    // §1164
    pub fn unpackage(&mut self) {
        let mut p: halfword = 0; // §1164
        let mut r: halfword = 0; // §1164
        let mut c: i32 = 0; // §1164
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<9606998>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            'l_done_f: {
                if (self.cur_chr > copy_code) {
                    // §1674
                    {
                        { let __ix1453 = self.cur_list.tail_field; let __v1454 = (*self.disc_ptr.at::<3>(crate::ix::U(((self.cur_chr) - 1) as usize))); __av_mem[crate::ix::U((__ix1453) as usize)].set_hh_rh(__v1454); }
                        self.disc_ptr[crate::ix::U(((self.cur_chr) - 1) as usize)] = (268435455i32).wrapping_neg();
                        break 'l_done_f;
                    }
                }
                // §1164
                c = self.cur_chr;
                self.scan_register_num();
                if (self.cur_val < 256i32) {
                    p = __av_eqtb[crate::ix::U((((box_base).wrapping_add(self.cur_val)) - 1) as usize)].hh_rh();
                } else {
                    {
                        self.find_sa_element(box_val, self.cur_val, false);
                        if (self.cur_ptr == (268435455i32).wrapping_neg()) {
                            p = (268435455i32).wrapping_neg();
                        } else {
                            p = __av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(1i32)) as usize)].hh_rh();
                        }
                    }
                }
                if (p == (268435455i32).wrapping_neg()) {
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
                                self.print_nl(65544i32);
                            }
                            self.print(66532i32);
                        }
                        {
                            self.help_ptr = 3i32;
                            self.help_line[crate::ix::U((2i32) as usize)] = 66533i32;
                            self.help_line[crate::ix::U((1i32) as usize)] = 66534i32;
                            self.help_line[crate::ix::U((0i32) as usize)] = 66535i32;
                        }
                        self.error();
                        break 'l_exit_f;
                    }
                }
                if (c == copy_code) {
                    { let __ix1455 = self.cur_list.tail_field; let __v1456 = self.copy_node_list(__av_mem[crate::ix::U(((p).wrapping_add(5i32)) as usize)].hh_rh()); __av_mem[crate::ix::U((__ix1455) as usize)].set_hh_rh(__v1456); }
                } else {
                    {
                        { let __ix1457 = self.cur_list.tail_field; let __v1458 = __av_mem[crate::ix::U(((p).wrapping_add(5i32)) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1457) as usize)].set_hh_rh(__v1458); }
                        if (self.cur_val < 256i32) {
                            { let __ix1459 = (box_base).wrapping_add(self.cur_val); __av_eqtb[crate::ix::U(((__ix1459) - 1) as usize)].set_hh_rh((268435455i32).wrapping_neg()); }
                        } else {
                            {
                                self.find_sa_element(box_val, self.cur_val, false);
                                if (self.cur_ptr != (268435455i32).wrapping_neg()) {
                                    {
                                        { let __ix1460 = (self.cur_ptr).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1460) as usize)].set_hh_rh((268435455i32).wrapping_neg()); }
                                        { let __ix1461 = (self.cur_ptr).wrapping_add(1i32); let __v1462 = (__av_mem[crate::ix::U(((self.cur_ptr).wrapping_add(1i32)) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1461) as usize)].set_hh_lh(__v1462); }
                                        self.delete_sa_ref(self.cur_ptr);
                                    }
                                }
                            }
                        }
                        self.free_node(p, box_node_size);
                    }
                }
            }
            while (__av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh() != (268435455i32).wrapping_neg()) {
                {
                    r = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                    if ((!(r >= self.hi_mem_min)) && (__av_mem[crate::ix::U((r) as usize)].hh_b0() == margin_kern_node)) {
                        {
                            { let __ix1463 = self.cur_list.tail_field; let __v1464 = __av_mem[crate::ix::U((r) as usize)].hh_rh(); __av_mem[crate::ix::U((__ix1463) as usize)].set_hh_rh(__v1464); }
                            self.free_node(r, margin_kern_node_size);
                        }
                    }
                    self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                }
            }
        }
    }

    /// @<Declare act...
    // §1167
    pub fn append_italic_correction(&mut self) {
        let mut p: halfword = 0; // §1167
        let mut f: internal_font_number = 0; // §1167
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
                            if (__av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_b0() == whatsit_node) {
                                {
                                    if ((__av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_b1() >= native_word_node) && (__av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_b1() <= native_word_node_AT)) {
                                        {
                                            {
                                                { let __ix1465 = self.cur_list.tail_field; let __v1466 = { let __a1467_0 = self.get_native_italic_correction(self.cur_list.tail_field); self.new_kern(__a1467_0) }; __av_mem[crate::ix::U((__ix1465) as usize)].set_hh_rh(__v1466); }
                                                self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                                            }
                                            { let __ix1468 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1468) as usize)].set_hh_b1(explicit); }
                                        }
                                    } else {
                                        if (__av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_b1() == glyph_node) {
                                            {
                                                {
                                                    { let __ix1469 = self.cur_list.tail_field; let __v1470 = { let __a1471_0 = self.get_native_glyph_italic_correction(self.cur_list.tail_field); self.new_kern(__a1471_0) }; __av_mem[crate::ix::U((__ix1469) as usize)].set_hh_rh(__v1470); }
                                                    self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                                                }
                                                { let __ix1472 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1472) as usize)].set_hh_b1(explicit); }
                                            }
                                        }
                                    }
                                    break 'l_exit_f;
                                }
                            } else {
                                break 'l_exit_f;
                            }
                        }
                    }
                    f = __av_mem[crate::ix::U((p) as usize)].hh_b0();
                    {
                        { let __ix1473 = self.cur_list.tail_field; let __v1474 = { let __a1475_0 = { let __s1478 = (((*self.italic_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(({ let __s1477 = ({ let __a1476_0 = ((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(self.effective_char(true, f, __av_mem[crate::ix::U((p) as usize)].hh_b1())); self.char_info_loc(__a1476_0) }) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1477))) }.qqqq_b2() / 4i32))) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1478))) }.int(); self.new_kern(__a1475_0) }; __av_mem[crate::ix::U((__ix1473) as usize)].set_hh_rh(__v1474); }
                        self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
                    }
                    { let __ix1479 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1479) as usize)].set_hh_b1(explicit); }
                }
            }
        }
    }

    /// The space factor does not change when we append a discretionary node,
    /// but it starts out as 1000 in the subsidiary lists.
    /// @<Declare act...
    // §1171
    pub fn append_discretionary(&mut self) {
        let mut c: i32 = 0; // §1171
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<9606998>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        {
            { let __ix1480 = self.cur_list.tail_field; let __v1481 = self.new_disc(); __av_mem[crate::ix::U((__ix1480) as usize)].set_hh_rh(__v1481); }
            self.cur_list.tail_field = __av_mem[crate::ix::U((self.cur_list.tail_field) as usize)].hh_rh();
        }
        if (self.cur_chr == 1i32) {
            {
                c = (*self.hyphen_char.at::<9001>(crate::ix::U((__av_eqtb[crate::ix::U(((cur_font_loc) - 1) as usize)].hh_rh()) as usize)));
                if (c >= 0i32) {
                    if (c <= biggest_char) {
                        { let __ix1482 = (self.cur_list.tail_field).wrapping_add(1i32); let __v1483 = self.new_character(__av_eqtb[crate::ix::U(((cur_font_loc) - 1) as usize)].hh_rh(), c); __av_mem[crate::ix::U((__ix1482) as usize)].set_hh_lh(__v1483); }
                    }
                }
            }
        } else {
            {
                self.save_ptr = (self.save_ptr).wrapping_add(1i32);
                { let __ix1484 = (self.save_ptr).wrapping_sub(1i32); self.save_stack[crate::ix::U((__ix1484) as usize)].set_int(0i32); }
                self.new_save_level(disc_group);
                self.scan_left_brace();
                self.push_nest();
                self.cur_list.mode_field = (105i32).wrapping_neg();
                self.cur_list.aux_field.set_hh_lh(1000i32);
            }
        }
    }

    /// @<Declare act...
    // §1173
    pub fn build_discretionary(&mut self) {
        let mut p: halfword = 0; // §1173
        let mut q: halfword = 0; // §1173
        let mut n: i32 = 0; // §1173
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            'l_done_f: {
                self.unsave();
                // §1175
                q = self.cur_list.head_field;
                p = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                n = 0i32;
                while (p != (268435455i32).wrapping_neg()) {
                    {
                        if (!(p >= self.hi_mem_min)) {
                            if (__av_mem[crate::ix::U((p) as usize)].hh_b0() > rule_node) {
                                if (__av_mem[crate::ix::U((p) as usize)].hh_b0() != kern_node) {
                                    if (__av_mem[crate::ix::U((p) as usize)].hh_b0() != ligature_node) {
                                        if ((__av_mem[crate::ix::U((p) as usize)].hh_b0() != whatsit_node) || ((!((__av_mem[crate::ix::U((p) as usize)].hh_b1() >= native_word_node) && (__av_mem[crate::ix::U((p) as usize)].hh_b1() <= native_word_node_AT))) && (__av_mem[crate::ix::U((p) as usize)].hh_b1() != glyph_node))) {
                                            {
                                                {
                                                    self.dg_mark();
                                                    if (self.interaction == error_stop_mode) {
                                                    }
                                                    if self.file_line_error_style_p {
                                                        self.print_file_line();
                                                    } else {
                                                        self.print_nl(65544i32);
                                                    }
                                                    self.print(66542i32);
                                                }
                                                {
                                                    self.help_ptr = 1i32;
                                                    self.help_line[crate::ix::U((0i32) as usize)] = 66543i32;
                                                }
                                                self.error();
                                                self.begin_diagnostic();
                                                self.print_nl(66544i32);
                                                self.show_box(p);
                                                self.end_diagnostic(true);
                                                self.flush_node_list(p);
                                                __av_mem[crate::ix::U((q) as usize)].set_hh_rh((268435455i32).wrapping_neg());
                                                break 'l_done_f;
                                            }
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
            // §1173
            p = __av_mem[crate::ix::U((self.cur_list.head_field) as usize)].hh_rh();
            self.pop_nest();
            match (*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_sub(1i32)) as usize))).int() {
                0 => {
                    { let __ix1485 = (self.cur_list.tail_field).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1485) as usize)].set_hh_lh(p); }
                }
                1 => {
                    { let __ix1486 = (self.cur_list.tail_field).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1486) as usize)].set_hh_rh(p); }
                }
                2 => {
                    // §1174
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
                                        self.print_nl(65544i32);
                                    }
                                    self.print(66536i32);
                                }
                                self.print_esc(65639i32);
                                {
                                    self.help_ptr = 2i32;
                                    self.help_line[crate::ix::U((1i32) as usize)] = 66537i32;
                                    self.help_line[crate::ix::U((0i32) as usize)] = 66538i32;
                                }
                                self.flush_node_list(p);
                                n = 0i32;
                                self.error();
                            }
                        } else {
                            { let __ix1487 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1487) as usize)].set_hh_rh(p); }
                        }
                        if (n <= max_quarterword) {
                            { let __ix1488 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1488) as usize)].set_hh_b1(n); }
                        } else {
                            {
                                {
                                    self.dg_mark();
                                    if (self.interaction == error_stop_mode) {
                                    }
                                    if self.file_line_error_style_p {
                                        self.print_file_line();
                                    } else {
                                        self.print_nl(65544i32);
                                    }
                                    self.print(66539i32);
                                }
                                {
                                    self.help_ptr = 2i32;
                                    self.help_line[crate::ix::U((1i32) as usize)] = 66540i32;
                                    self.help_line[crate::ix::U((0i32) as usize)] = 66541i32;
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
            // §1173
            { let __ix1489 = (self.save_ptr).wrapping_sub(1i32); let __v1490 = ((*self.save_stack.at::<200001>(crate::ix::U(((self.save_ptr).wrapping_sub(1i32)) as usize))).int()).wrapping_add(1i32); self.save_stack[crate::ix::U((__ix1489) as usize)].set_int(__v1490); }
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
    // §1177
    pub fn make_accent(&mut self) {
        let mut s: f64 = 0.0; // §1177
        let mut t: f64 = 0.0; // §1177
        let mut p: halfword = 0; // §1177
        let mut q: halfword = 0; // §1177
        let mut r: halfword = 0; // §1177
        let mut f: internal_font_number = 0; // §1177
        let mut a: scaled = 0; // §1177
        let mut h: scaled = 0; // §1177
        let mut x: scaled = 0; // §1177
        let mut w: scaled = 0; // §1177
        let mut delta: scaled = 0; // §1177
        let mut lsb: scaled = 0; // §1177
        let mut rsb: scaled = 0; // §1177
        let mut i: four_quarters = four_quarters::default(); // §1177
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<9606998>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        self.scan_char_num();
        f = __av_eqtb[crate::ix::U(((cur_font_loc) - 1) as usize)].hh_rh();
        p = self.new_character(f, self.cur_val);
        if (p != (268435455i32).wrapping_neg()) {
            {
                x = (*self.font_info.at::<8000001>(crate::ix::U(((x_height_code).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((f) as usize))))) as usize))).int();
                s = ((((*self.font_info.at::<8000001>(crate::ix::U(((slant_code).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((f) as usize))))) as usize))).int()) as f64) / 65536.0f64);
                if (((*self.font_area.at::<9001>(crate::ix::U((f) as usize))) == aat_font_flag) || ((*self.font_area.at::<9001>(crate::ix::U((f) as usize))) == otgr_font_flag)) {
                    {
                        a = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].int();
                        if (a == 0i32) {
                            { let mut __f2 = ::core::mem::take(&mut lsb); let mut __f3 = ::core::mem::take(&mut rsb); let __r = self.get_native_char_sidebearings(f, self.cur_val, &mut __f2, &mut __f3); lsb = __f2; rsb = __f3; __r };
                        }
                    }
                } else {
                    a = { let __s1493 = (((*self.width_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add({ let __s1492 = ({ let __a1491_0 = ((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(self.effective_char(true, f, __av_mem[crate::ix::U((p) as usize)].hh_b1())); self.char_info_loc(__a1491_0) }) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1492))) }.qqqq_b0())) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1493))) }.int();
                }
                self.do_assignments();
                // §1178
                q = (268435455i32).wrapping_neg();
                f = __av_eqtb[crate::ix::U(((cur_font_loc) - 1) as usize)].hh_rh();
                if (((self.cur_cmd == letter) || (self.cur_cmd == other_char)) || (self.cur_cmd == char_given)) {
                    {
                        q = self.new_character(f, self.cur_chr);
                        self.cur_val = self.cur_chr;
                    }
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
                // §1177
                if (q != (268435455i32).wrapping_neg()) {
                    // §1179
                    {
                        t = ((((*self.font_info.at::<8000001>(crate::ix::U(((slant_code).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((f) as usize))))) as usize))).int()) as f64) / 65536.0f64);
                        if (((*self.font_area.at::<9001>(crate::ix::U((f) as usize))) == aat_font_flag) || ((*self.font_area.at::<9001>(crate::ix::U((f) as usize))) == otgr_font_flag)) {
                            {
                                w = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int();
                                { let mut __f2 = ::core::mem::take(&mut h); let mut __f3 = ::core::mem::take(&mut delta); let __r = self.get_native_char_height_depth(f, self.cur_val, &mut __f2, &mut __f3); h = __f2; delta = __f3; __r };
                            }
                        } else {
                            {
                                i = { let __s1495 = ({ let __a1494_0 = ((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(self.effective_char(true, f, __av_mem[crate::ix::U((q) as usize)].hh_b1())); self.char_info_loc(__a1494_0) }) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s1495))) }.qqqq();
                                w = (*self.font_info.at::<8000001>(crate::ix::U((((*self.width_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add(i.b0())) as usize))).int();
                                h = (*self.font_info.at::<8000001>(crate::ix::U((((*self.height_base.at::<9001>(crate::ix::U((f) as usize)))).wrapping_add((i.b1() / 16i32))) as usize))).int();
                            }
                        }
                        if (h != x) {
                            {
                                p = self.hpack(p, 0i32, additional);
                                __av_mem[crate::ix::U(((p).wrapping_add(4i32)) as usize)].set_int((x).wrapping_sub(h));
                            }
                        }
                        if ((((*self.font_area.at::<9001>(crate::ix::U((f) as usize))) == aat_font_flag) || ((*self.font_area.at::<9001>(crate::ix::U((f) as usize))) == otgr_font_flag)) && (a == 0i32)) {
                            delta = crate::system::pas_round((((((((w).wrapping_sub(lsb)).wrapping_add(rsb)) as f64) / 2.0f64) + (((h) as f64) * t)) - (((x) as f64) * s)));
                        } else {
                            delta = crate::system::pas_round(((((((w).wrapping_sub(a)) as f64) / 2.0f64) + (((h) as f64) * t)) - (((x) as f64) * s)));
                        }
                        r = self.new_kern(delta);
                        __av_mem[crate::ix::U((r) as usize)].set_hh_b1(acc_kern);
                        { let __ix1496 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1496) as usize)].set_hh_rh(r); }
                        __av_mem[crate::ix::U((r) as usize)].set_hh_rh(p);
                        self.cur_list.tail_field = self.new_kern(((a).wrapping_neg()).wrapping_sub(delta));
                        { let __ix1497 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1497) as usize)].set_hh_b1(acc_kern); }
                        { let __v1498 = self.cur_list.tail_field; __av_mem[crate::ix::U((p) as usize)].set_hh_rh(__v1498); }
                        p = q;
                    }
                }
                // §1177
                { let __ix1499 = self.cur_list.tail_field; __av_mem[crate::ix::U((__ix1499) as usize)].set_hh_rh(p); }
                self.cur_list.tail_field = p;
                self.cur_list.aux_field.set_hh_lh(1000i32);
            }
        }
    }

    /// @<Declare act...
    // §1181
    pub fn align_error(&mut self) {
        if ((self.align_state).wrapping_abs() > 2i32) {
            // §1182
            {
                {
                    self.dg_mark();
                    if (self.interaction == error_stop_mode) {
                    }
                    if self.file_line_error_style_p {
                        self.print_file_line();
                    } else {
                        self.print_nl(65544i32);
                    }
                    self.print(66549i32);
                }
                self.print_cmd_chr(self.cur_cmd, self.cur_chr);
                if (self.cur_tok == 8388646i32) {
                    {
                        {
                            self.help_ptr = 6i32;
                            self.help_line[crate::ix::U((5i32) as usize)] = 66550i32;
                            self.help_line[crate::ix::U((4i32) as usize)] = 66551i32;
                            self.help_line[crate::ix::U((3i32) as usize)] = 66552i32;
                            self.help_line[crate::ix::U((2i32) as usize)] = 66553i32;
                            self.help_line[crate::ix::U((1i32) as usize)] = 66554i32;
                            self.help_line[crate::ix::U((0i32) as usize)] = 66555i32;
                        }
                    }
                } else {
                    {
                        {
                            self.help_ptr = 5i32;
                            self.help_line[crate::ix::U((4i32) as usize)] = 66550i32;
                            self.help_line[crate::ix::U((3i32) as usize)] = 66556i32;
                            self.help_line[crate::ix::U((2i32) as usize)] = 66553i32;
                            self.help_line[crate::ix::U((1i32) as usize)] = 66554i32;
                            self.help_line[crate::ix::U((0i32) as usize)] = 66555i32;
                        }
                    }
                }
                self.error();
            }
        } else {
            // §1181
            {
                self.back_input();
                if (self.align_state < 0i32) {
                    {
                        {
                            self.dg_mark();
                            if (self.interaction == error_stop_mode) {
                            }
                            if self.file_line_error_style_p {
                                self.print_file_line();
                            } else {
                                self.print_nl(65544i32);
                            }
                            self.print(65990i32);
                        }
                        self.align_state = (self.align_state).wrapping_add(1i32);
                        self.cur_tok = 2097275i32;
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
                                self.print_nl(65544i32);
                            }
                            self.print(66545i32);
                        }
                        self.align_state = (self.align_state).wrapping_sub(1i32);
                        self.cur_tok = 4194429i32;
                    }
                }
                {
                    self.help_ptr = 3i32;
                    self.help_line[crate::ix::U((2i32) as usize)] = 66546i32;
                    self.help_line[crate::ix::U((1i32) as usize)] = 66547i32;
                    self.help_line[crate::ix::U((0i32) as usize)] = 66548i32;
                }
                self.ins_error();
            }
        }
    }

    /// The help messages here contain a little white lie, since \.{\\noalign}
    /// and \.{\\omit} are allowed also after `\.{\\noalign\{...\}}'.
    /// @<Declare act...
    // §1183
    pub fn no_align_error(&mut self) {
        {
            self.dg_mark();
            if (self.interaction == error_stop_mode) {
            }
            if self.file_line_error_style_p {
                self.print_file_line();
            } else {
                self.print_nl(65544i32);
            }
            self.print(66549i32);
        }
        self.print_esc(65848i32);
        {
            self.help_ptr = 2i32;
            self.help_line[crate::ix::U((1i32) as usize)] = 66557i32;
            self.help_line[crate::ix::U((0i32) as usize)] = 66558i32;
        }
        self.error();
    }

    /// The help messages here contain a little white lie, since \.{\\noalign}
    /// and \.{\\omit} are allowed also after `\.{\\noalign\{...\}}'.
    /// @<Declare act...
    // §1183
    pub fn omit_error(&mut self) {
        {
            self.dg_mark();
            if (self.interaction == error_stop_mode) {
            }
            if self.file_line_error_style_p {
                self.print_file_line();
            } else {
                self.print_nl(65544i32);
            }
            self.print(66549i32);
        }
        self.print_esc(65851i32);
        {
            self.help_ptr = 2i32;
            self.help_line[crate::ix::U((1i32) as usize)] = 66559i32;
            self.help_line[crate::ix::U((0i32) as usize)] = 66558i32;
        }
        self.error();
    }

    /// An `align_group` code is supposed to remain on the `save_stack`
    /// during an entire alignment, until `fin_align` removes it.
    /// A devious user might force an `endv` command to occur just about anywhere;
    /// we must defeat such hacks.
    /// @<Declare act...
    // §1185
    pub fn do_endv(&mut self) {
        self.base_ptr = self.input_ptr;
        { let __ix1500 = self.base_ptr; let __v1501 = self.cur_input; self.input_stack[crate::ix::U((__ix1500) as usize)] = __v1501; }
        while ((((*self.input_stack.at::<10001>(crate::ix::U((self.base_ptr) as usize))).index_field != v_template) && ((*self.input_stack.at::<10001>(crate::ix::U((self.base_ptr) as usize))).loc_field == (268435455i32).wrapping_neg())) && ((*self.input_stack.at::<10001>(crate::ix::U((self.base_ptr) as usize))).state_field == token_list)) {
            self.base_ptr = (self.base_ptr).wrapping_sub(1i32);
        }
        if ((((*self.input_stack.at::<10001>(crate::ix::U((self.base_ptr) as usize))).index_field != v_template) || ((*self.input_stack.at::<10001>(crate::ix::U((self.base_ptr) as usize))).loc_field != (268435455i32).wrapping_neg())) || ((*self.input_stack.at::<10001>(crate::ix::U((self.base_ptr) as usize))).state_field != token_list)) {
            self.fatal_error(65924i32);
        }
        if (self.cur_group == align_group) {
            {
                self.end_graf();
                if self.fin_col() {
                    self.fin_row();
                }
            }
        } else {
            self.off_save();
        }
    }

    /// @<Declare act...
    // §1189
    pub fn cs_error(&mut self) {
        {
            self.dg_mark();
            if (self.interaction == error_stop_mode) {
            }
            if self.file_line_error_style_p {
                self.print_file_line();
            } else {
                self.print_nl(65544i32);
            }
            self.print(66168i32);
        }
        self.print_esc(65818i32);
        {
            self.help_ptr = 1i32;
            self.help_line[crate::ix::U((0i32) as usize)] = 66561i32;
        }
        self.error();
    }

    /// \[48] Building math lists.
    /// The routines that \TeX\ uses to create mlists are similar to those we have
    /// just seen for the generation of hlists and vlists. But it is necessary to
    /// make ``noads'' as well as nodes, so the reader should review the
    /// discussion of math mode data structures before trying to make sense out of
    /// the following program.
    /// Here is a little routine that needs to be done whenever a subformula
    /// is about to be processed. The parameter is a code like `math_group`.
    /// @<Declare act...
    // §1190
    pub fn push_math(&mut self, mut c: group_code) {
        self.push_nest();
        self.cur_list.mode_field = (209i32).wrapping_neg();
        self.cur_list.aux_field.set_int((268435455i32).wrapping_neg());
        self.new_save_level(c);
    }

    /// When calculating the natural width, `w`, of the final line preceding
    /// the display, we may have to copy all or part of its hlist.  We copy,
    /// however, only those parts of the original list that are relevant for the
    /// computation of `pre_display_size`.
    /// @<Declare subprocedures for `init_math`
    // §1544
    pub fn just_copy(&mut self, mut p: halfword, mut h: halfword, mut t: halfword) {
        let mut r: halfword = 0; // §1544
        let mut words: i32 = 0; // §1544
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        while (p != (268435455i32).wrapping_neg()) {
            {
                'l_not_found_f: {
                    'l_found_f: {
                        words = 1i32;
                        if (p >= self.hi_mem_min) {
                            r = self.get_avail();
                        } else {
                            match __av_mem[crate::ix::U((p) as usize)].hh_b0() {
                                hlist_node | vlist_node => {
                                    {
                                        r = self.get_node(box_node_size);
                                        // §1711
                                        { let __v1502 = __av_mem[crate::ix::U(((p).wrapping_add(7i32)) as usize)].hh_lh(); __av_mem[crate::ix::U(((r).wrapping_add(7i32)) as usize)].set_hh_lh(__v1502); }
                                        { let __v1503 = __av_mem[crate::ix::U(((p).wrapping_add(7i32)) as usize)].hh_rh(); __av_mem[crate::ix::U(((r).wrapping_add(7i32)) as usize)].set_hh_rh(__v1503); }
                                        // §1544
                                        { let __v1504 = __av_mem[crate::ix::U(((p).wrapping_add(6i32)) as usize)]; __av_mem[crate::ix::U(((r).wrapping_add(6i32)) as usize)] = __v1504; }
                                        { let __v1505 = __av_mem[crate::ix::U(((p).wrapping_add(5i32)) as usize)]; __av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)] = __v1505; }
                                        words = 5i32;
                                        __av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)].set_hh_rh((268435455i32).wrapping_neg());
                                    }
                                }
                                rule_node => {
                                    {
                                        r = self.get_node(rule_node_size);
                                        words = rule_node_size;
                                    }
                                }
                                ligature_node => {
                                    {
                                        r = self.get_avail();
                                        { let __v1506 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)]; __av_mem[crate::ix::U((r) as usize)] = __v1506; }
                                        break 'l_found_f;
                                    }
                                }
                                kern_node | math_node => {
                                    {
                                        words = medium_node_size;
                                        r = self.get_node(words);
                                    }
                                }
                                glue_node => {
                                    {
                                        r = self.get_node(medium_node_size);
                                        { let __ix1507 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_lh(); let __v1508 = (__av_mem[crate::ix::U((__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_lh()) as usize)].hh_rh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1507) as usize)].set_hh_rh(__v1508); }
                                        // §1713
                                        { let __v1509 = __av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].hh_lh(); __av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].set_hh_lh(__v1509); }
                                        { let __v1510 = __av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].hh_rh(); __av_mem[crate::ix::U(((r).wrapping_add(2i32)) as usize)].set_hh_rh(__v1510); }
                                        // §1544
                                        { let __v1511 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_lh(); __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].set_hh_lh(__v1511); }
                                        __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].set_hh_rh((268435455i32).wrapping_neg());
                                    }
                                }
                                whatsit_node => {
                                    // §1417
                                    match __av_mem[crate::ix::U((p) as usize)].hh_b1() {
                                        open_node => {
                                            {
                                                r = self.get_node(open_node_size);
                                                words = open_node_size;
                                            }
                                        }
                                        write_node | special_node | latespecial_node => {
                                            {
                                                r = self.get_node(write_node_size);
                                                { let __ix1512 = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(); let __v1513 = (__av_mem[crate::ix::U((__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh()) as usize)].hh_lh()).wrapping_add(1i32); __av_mem[crate::ix::U((__ix1512) as usize)].set_hh_lh(__v1513); }
                                                words = write_node_size;
                                            }
                                        }
                                        close_node | language_node => {
                                            {
                                                r = self.get_node(small_node_size);
                                                words = small_node_size;
                                            }
                                        }
                                        native_word_node | native_word_node_AT => {
                                            {
                                                words = __av_mem[crate::ix::U(((p).wrapping_add(4i32)) as usize)].qqqq_b0();
                                                r = self.get_node(words);
                                                while (words > 0i32) {
                                                    {
                                                        words = (words).wrapping_sub(1i32);
                                                        { let __v1514 = __av_mem[crate::ix::U(((p).wrapping_add(words)) as usize)]; __av_mem[crate::ix::U(((r).wrapping_add(words)) as usize)] = __v1514; }
                                                    }
                                                }
                                                __av_mem[crate::ix::U(((r).wrapping_add(5i32)) as usize)].set_int(null_ptr);
                                                __av_mem[crate::ix::U(((r).wrapping_add(4i32)) as usize)].set_qqqq_b3(0i32);
                                                self.copy_native_glyph_info(p, r);
                                            }
                                        }
                                        glyph_node => {
                                            {
                                                r = self.get_node(glyph_node_size);
                                                words = glyph_node_size;
                                            }
                                        }
                                        pic_node | pdf_node => {
                                            {
                                                words = (pic_node_size).wrapping_add(((__av_mem[crate::ix::U(((p).wrapping_add(4i32)) as usize)].hh_b0()).wrapping_add(7i32) / 8i32));
                                                r = self.get_node(words);
                                            }
                                        }
                                        pdf_save_pos_node => {
                                            r = self.get_node(small_node_size);
                                        }
                                        _ => {
                                            self.confusion(66770i32);
                                        }
                                    }
                                }
                                _ => {
                                    // §1544
                                    break 'l_not_found_f;
                                }
                            }
                        }
                        while (words > 0i32) {
                            {
                                words = (words).wrapping_sub(1i32);
                                { let __v1515 = __av_mem[crate::ix::U(((p).wrapping_add(words)) as usize)]; __av_mem[crate::ix::U(((r).wrapping_add(words)) as usize)] = __v1515; }
                            }
                        }
                    }
                    __av_mem[crate::ix::U((h) as usize)].set_hh_rh(r);
                    h = r;
                }
                p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
            }
        }
        __av_mem[crate::ix::U((h) as usize)].set_hh_rh(t);
    }

}
