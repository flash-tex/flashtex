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
    /// Finally, the function `fract(x,n,d,max_answer)` computes the integer
    /// $q=\lfloor xn/d+{1\over2}\rfloor$, when $x$, $n$, and $d$ are positive
    /// and the result does not exceed `max_answer`.  We can't use floating
    /// point arithmetic since the routine must produce identical results in all
    /// cases; and it would be too dangerous to multiply by~`n` and then divide
    /// by~`d`, in separate operations, since overflow might well occur.  Hence
    /// this subroutine simulates double precision arithmetic, somewhat
    /// analogous to \MF's `make_fraction` and `take_fraction` routines.
    // §1800
    pub fn fract(&mut self, mut x: i32, mut n: i32, mut d: i32, mut max_answer: i32) -> i32 {
        let mut fract: i32 = 0;
        let mut negative: bool = false; // §1800
        let mut a: i32 = 0; // §1800
        let mut f: i32 = 0; // §1800
        let mut h: i32 = 0; // §1800
        let mut r: i32 = 0; // §1800
        let mut t: i32 = 0; // §1800
        'l_done_f: {
            'l_L88_f: {
                'l_found_f: {
                    'l_found1_f: {
                        if (d == 0i32) {
                            break 'l_L88_f;
                        }
                        a = 0i32;
                        if (d > 0i32) {
                            negative = false;
                        } else {
                            {
                                d = (d).wrapping_neg();
                                negative = true;
                            }
                        }
                        if (x < 0i32) {
                            {
                                x = (x).wrapping_neg();
                                negative = (!negative);
                            }
                        } else {
                            if (x == 0i32) {
                                break 'l_done_f;
                            }
                        }
                        if (n < 0i32) {
                            {
                                n = (n).wrapping_neg();
                                negative = (!negative);
                            }
                        }
                        t = (n).total_div(d);
                        if (t > (max_answer).total_div(x)) {
                            break 'l_L88_f;
                        }
                        a = (t).wrapping_mul(x);
                        n = (n).wrapping_sub((t).wrapping_mul(d));
                        if (n == 0i32) {
                            break 'l_found_f;
                        }
                        t = (x).total_div(d);
                        if (t > ((max_answer).wrapping_sub(a)).total_div(n)) {
                            break 'l_L88_f;
                        }
                        a = (a).wrapping_add((t).wrapping_mul(n));
                        x = (x).wrapping_sub((t).wrapping_mul(d));
                        if (x == 0i32) {
                            break 'l_found_f;
                        }
                        if (x < n) {
                            {
                                t = x;
                                x = n;
                                n = t;
                            }
                        }
                        // §1801
                        f = 0i32;
                        r = (d / 2i32).wrapping_sub(d);
                        h = (r).wrapping_neg();
                        while true {
                            {
                                if (((n) % 2) != 0) {
                                    {
                                        r = (r).wrapping_add(x);
                                        if (r >= 0i32) {
                                            {
                                                r = (r).wrapping_sub(d);
                                                f = (f).wrapping_add(1i32);
                                            }
                                        }
                                    }
                                }
                                n = (n / 2i32);
                                if (n == 0i32) {
                                    break 'l_found1_f;
                                }
                                if (x < h) {
                                    x = (x).wrapping_add(x);
                                } else {
                                    {
                                        t = (x).wrapping_sub(d);
                                        x = (t).wrapping_add(x);
                                        f = (f).wrapping_add(n);
                                        if (x < n) {
                                            {
                                                if (x == 0i32) {
                                                    break 'l_found1_f;
                                                }
                                                t = x;
                                                x = n;
                                                n = t;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if (f > (max_answer).wrapping_sub(a)) {
                        // §1800
                        break 'l_L88_f;
                    }
                    a = (a).wrapping_add(f);
                }
                if negative {
                    a = (a).wrapping_neg();
                }
                break 'l_done_f;
            }
            {
                self.arith_error = true;
                a = 0i32;
            }
        }
        fract = a;
        fract
    }

    /// The `scan_expr` procedure scans and evaluates an expression.
    /// @<Declare procedures needed for expressions
    // §1783
    pub fn scan_expr(&mut self) {
        let mut a: bool = false; // §1783
        let mut b: bool = false; // §1783
        let mut l: small_number = 0; // §1783
        let mut r: small_number = 0; // §1783
        let mut s: small_number = 0; // §1783
        let mut o: small_number = 0; // §1783
        let mut e: i32 = 0; // §1783
        let mut t: i32 = 0; // §1783
        let mut f: i32 = 0; // §1783
        let mut n: i32 = 0; // §1783
        let mut p: halfword = 0; // §1783
        let mut q: halfword = 0; // §1783
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        l = self.cur_val_level;
        a = self.arith_error;
        b = false;
        p = null;
        self.expand_depth_count = (self.expand_depth_count).wrapping_add(1i32);
        if (self.expand_depth_count >= self.expand_depth) {
            self.overflow(716i32, self.expand_depth);
        }
        'l_restart_b: loop {
            // §1784
            r = expr_none;
            e = 0i32;
            s = expr_none;
            t = 0i32;
            n = 0i32;
            'l_continue_b: loop {
                if (s == expr_none) {
                    o = l;
                } else {
                    o = int_val;
                }
                // §433
                loop {
                    self.get_x_token();
                    if (self.cur_cmd != spacer) {
                        break;
                    }
                }
                // §1786
                if (self.cur_tok == 3112i32) {
                    // §1789
                    {
                        q = self.get_node(expr_node_size);
                        __av_mem[crate::ix::U((q) as usize)].set_hh_rh(p);
                        __av_mem[crate::ix::U((q) as usize)].set_hh_b0(l);
                        __av_mem[crate::ix::U((q) as usize)]
                            .set_hh_b1(((4i32).wrapping_mul(s)).wrapping_add(r));
                        __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_int(e);
                        __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].set_int(t);
                        __av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].set_int(n);
                        p = q;
                        l = o;
                        continue 'l_restart_b;
                    }
                }
                // §1786
                self.back_input();
                if (o == int_val) {
                    self.scan_int();
                } else {
                    if (o == dimen_val) {
                        self.scan_dimen(false, false, false);
                    } else {
                        if (o == glue_val) {
                            self.scan_normal_glue();
                        } else {
                            self.scan_mu_glue();
                        }
                    }
                }
                f = self.cur_val;
                'l_found_b: loop {
                    // §1784
                    loop {
                        // §433
                        self.get_x_token();
                        if (self.cur_cmd != spacer) {
                            break;
                        }
                    }
                    // §1785
                    if (self.cur_tok == 3115i32) {
                        o = expr_add;
                    } else {
                        if (self.cur_tok == 3117i32) {
                            o = expr_sub;
                        } else {
                            if (self.cur_tok == 3114i32) {
                                o = expr_mult;
                            } else {
                                if (self.cur_tok == 3119i32) {
                                    o = expr_div;
                                } else {
                                    {
                                        o = expr_none;
                                        if (p == null) {
                                            {
                                                if (self.cur_cmd != relax) {
                                                    self.back_input();
                                                }
                                            }
                                        } else {
                                            if (self.cur_tok != 3113i32) {
                                                {
                                                    {
                                                        self.dg_mark();
                                                        if (self.interaction == error_stop_mode) {}
                                                        if self.file_line_error_style_p {
                                                            self.print_file_line();
                                                        } else {
                                                            self.print_nl(264i32);
                                                        }
                                                        self.print(2078i32);
                                                    }
                                                    {
                                                        self.help_ptr = 1i32;
                                                        self.help_line
                                                            [crate::ix::U((0i32) as usize)] =
                                                            2079i32;
                                                    }
                                                    self.back_error();
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    // §1784
                    self.arith_error = b;
                    // §1791
                    if ((l == int_val) || (s > expr_sub)) {
                        {
                            if ((f > infinity) || (f < (2147483647i32).wrapping_neg())) {
                                {
                                    self.arith_error = true;
                                    f = 0i32;
                                }
                            }
                        }
                    } else {
                        if (l == dimen_val) {
                            {
                                if ((((f) as i64).abs()) > ((max_dimen) as i64)) {
                                    {
                                        self.arith_error = true;
                                        f = 0i32;
                                    }
                                }
                            }
                        } else {
                            {
                                if ((((((__av_mem[crate::ix::U(((f).wrapping_add(1i32)) as usize)]
                                    .int()) as i64)
                                    .abs())
                                    > ((max_dimen) as i64))
                                    || ((((__av_mem
                                        [crate::ix::U(((f).wrapping_add(2i32)) as usize)]
                                    .int()) as i64)
                                        .abs())
                                        > ((max_dimen) as i64)))
                                    || ((((__av_mem
                                        [crate::ix::U(((f).wrapping_add(3i32)) as usize)]
                                    .int()) as i64)
                                        .abs())
                                        > ((max_dimen) as i64)))
                                {
                                    {
                                        self.arith_error = true;
                                        self.delete_glue_ref(f);
                                        f = self.new_spec(zero_glue);
                                    }
                                }
                            }
                        }
                    }
                    // §1784
                    match s {
                        expr_none => {
                            // §1792
                            if ((l >= glue_val) && (o != expr_none)) {
                                {
                                    t = self.new_spec(f);
                                    self.delete_glue_ref(f);
                                    if (__av_mem[crate::ix::U(((t).wrapping_add(2i32)) as usize)]
                                        .int()
                                        == 0i32)
                                    {
                                        __av_mem[crate::ix::U((t) as usize)].set_hh_b0(normal);
                                    }
                                    if (__av_mem[crate::ix::U(((t).wrapping_add(3i32)) as usize)]
                                        .int()
                                        == 0i32)
                                    {
                                        __av_mem[crate::ix::U((t) as usize)].set_hh_b1(normal);
                                    }
                                }
                            } else {
                                t = f;
                            }
                        }
                        expr_mult => {
                            // §1796
                            if (o == expr_div) {
                                {
                                    n = f;
                                    o = expr_scale;
                                }
                            } else {
                                if (l == int_val) {
                                    t = self.mult_and_add(t, f, 0i32, 2147483647i32);
                                } else {
                                    if (l == dimen_val) {
                                        t = self.mult_and_add(t, f, 0i32, 1073741823i32);
                                    } else {
                                        {
                                            {
                                                let __v370 = self.mult_and_add(
                                                    __av_mem[crate::ix::U(
                                                        ((t).wrapping_add(1i32)) as usize,
                                                    )]
                                                    .int(),
                                                    f,
                                                    0i32,
                                                    1073741823i32,
                                                );
                                                __av_mem[crate::ix::U(
                                                    ((t).wrapping_add(1i32)) as usize,
                                                )]
                                                .set_int(__v370);
                                            }
                                            {
                                                let __v371 = self.mult_and_add(
                                                    __av_mem[crate::ix::U(
                                                        ((t).wrapping_add(2i32)) as usize,
                                                    )]
                                                    .int(),
                                                    f,
                                                    0i32,
                                                    1073741823i32,
                                                );
                                                __av_mem[crate::ix::U(
                                                    ((t).wrapping_add(2i32)) as usize,
                                                )]
                                                .set_int(__v371);
                                            }
                                            {
                                                let __v372 = self.mult_and_add(
                                                    __av_mem[crate::ix::U(
                                                        ((t).wrapping_add(3i32)) as usize,
                                                    )]
                                                    .int(),
                                                    f,
                                                    0i32,
                                                    1073741823i32,
                                                );
                                                __av_mem[crate::ix::U(
                                                    ((t).wrapping_add(3i32)) as usize,
                                                )]
                                                .set_int(__v372);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        expr_div => {
                            // §1797
                            if (l < glue_val) {
                                t = self.quotient(t, f);
                            } else {
                                {
                                    {
                                        let __v373 = self.quotient(
                                            __av_mem
                                                [crate::ix::U(((t).wrapping_add(1i32)) as usize)]
                                            .int(),
                                            f,
                                        );
                                        __av_mem[crate::ix::U(((t).wrapping_add(1i32)) as usize)]
                                            .set_int(__v373);
                                    }
                                    {
                                        let __v374 = self.quotient(
                                            __av_mem
                                                [crate::ix::U(((t).wrapping_add(2i32)) as usize)]
                                            .int(),
                                            f,
                                        );
                                        __av_mem[crate::ix::U(((t).wrapping_add(2i32)) as usize)]
                                            .set_int(__v374);
                                    }
                                    {
                                        let __v375 = self.quotient(
                                            __av_mem
                                                [crate::ix::U(((t).wrapping_add(3i32)) as usize)]
                                            .int(),
                                            f,
                                        );
                                        __av_mem[crate::ix::U(((t).wrapping_add(3i32)) as usize)]
                                            .set_int(__v375);
                                    }
                                }
                            }
                        }
                        expr_scale => {
                            // §1799
                            if (l == int_val) {
                                t = self.fract(t, n, f, infinity);
                            } else {
                                if (l == dimen_val) {
                                    t = self.fract(t, n, f, max_dimen);
                                } else {
                                    {
                                        {
                                            let __v376 = self.fract(
                                                __av_mem[crate::ix::U(
                                                    ((t).wrapping_add(1i32)) as usize,
                                                )]
                                                .int(),
                                                n,
                                                f,
                                                max_dimen,
                                            );
                                            __av_mem
                                                [crate::ix::U(((t).wrapping_add(1i32)) as usize)]
                                            .set_int(__v376);
                                        }
                                        {
                                            let __v377 = self.fract(
                                                __av_mem[crate::ix::U(
                                                    ((t).wrapping_add(2i32)) as usize,
                                                )]
                                                .int(),
                                                n,
                                                f,
                                                max_dimen,
                                            );
                                            __av_mem
                                                [crate::ix::U(((t).wrapping_add(2i32)) as usize)]
                                            .set_int(__v377);
                                        }
                                        {
                                            let __v378 = self.fract(
                                                __av_mem[crate::ix::U(
                                                    ((t).wrapping_add(3i32)) as usize,
                                                )]
                                                .int(),
                                                n,
                                                f,
                                                max_dimen,
                                            );
                                            __av_mem
                                                [crate::ix::U(((t).wrapping_add(3i32)) as usize)]
                                            .set_int(__v378);
                                        }
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                    // §1784
                    if (o > expr_sub) {
                        s = o;
                    } else {
                        // §1793
                        {
                            s = expr_none;
                            if (r == expr_none) {
                                e = t;
                            } else {
                                if (l == int_val) {
                                    e = self.add_or_sub(e, t, infinity, (r == expr_sub));
                                } else {
                                    if (l == dimen_val) {
                                        e = self.add_or_sub(e, t, max_dimen, (r == expr_sub));
                                    } else {
                                        // §1795
                                        {
                                            {
                                                let __v379 = self.add_or_sub(
                                                    __av_mem[crate::ix::U(
                                                        ((e).wrapping_add(1i32)) as usize,
                                                    )]
                                                    .int(),
                                                    __av_mem[crate::ix::U(
                                                        ((t).wrapping_add(1i32)) as usize,
                                                    )]
                                                    .int(),
                                                    max_dimen,
                                                    (r == expr_sub),
                                                );
                                                __av_mem[crate::ix::U(
                                                    ((e).wrapping_add(1i32)) as usize,
                                                )]
                                                .set_int(__v379);
                                            }
                                            if (__av_mem[crate::ix::U((e) as usize)].hh_b0()
                                                == __av_mem[crate::ix::U((t) as usize)].hh_b0())
                                            {
                                                {
                                                    let __v380 = self.add_or_sub(
                                                        __av_mem[crate::ix::U(
                                                            ((e).wrapping_add(2i32)) as usize,
                                                        )]
                                                        .int(),
                                                        __av_mem[crate::ix::U(
                                                            ((t).wrapping_add(2i32)) as usize,
                                                        )]
                                                        .int(),
                                                        max_dimen,
                                                        (r == expr_sub),
                                                    );
                                                    __av_mem[crate::ix::U(
                                                        ((e).wrapping_add(2i32)) as usize,
                                                    )]
                                                    .set_int(__v380);
                                                }
                                            } else {
                                                if ((__av_mem[crate::ix::U((e) as usize)].hh_b0()
                                                    < __av_mem[crate::ix::U((t) as usize)].hh_b0())
                                                    && (__av_mem[crate::ix::U(
                                                        ((t).wrapping_add(2i32)) as usize,
                                                    )]
                                                    .int()
                                                        != 0i32))
                                                {
                                                    {
                                                        {
                                                            let __v381 = __av_mem[crate::ix::U(
                                                                ((t).wrapping_add(2i32)) as usize,
                                                            )]
                                                            .int();
                                                            __av_mem[crate::ix::U(
                                                                ((e).wrapping_add(2i32)) as usize,
                                                            )]
                                                            .set_int(__v381);
                                                        }
                                                        {
                                                            let __v382 = __av_mem
                                                                [crate::ix::U((t) as usize)]
                                                            .hh_b0();
                                                            __av_mem[crate::ix::U((e) as usize)]
                                                                .set_hh_b0(__v382);
                                                        }
                                                    }
                                                }
                                            }
                                            if (__av_mem[crate::ix::U((e) as usize)].hh_b1()
                                                == __av_mem[crate::ix::U((t) as usize)].hh_b1())
                                            {
                                                {
                                                    let __v383 = self.add_or_sub(
                                                        __av_mem[crate::ix::U(
                                                            ((e).wrapping_add(3i32)) as usize,
                                                        )]
                                                        .int(),
                                                        __av_mem[crate::ix::U(
                                                            ((t).wrapping_add(3i32)) as usize,
                                                        )]
                                                        .int(),
                                                        max_dimen,
                                                        (r == expr_sub),
                                                    );
                                                    __av_mem[crate::ix::U(
                                                        ((e).wrapping_add(3i32)) as usize,
                                                    )]
                                                    .set_int(__v383);
                                                }
                                            } else {
                                                if ((__av_mem[crate::ix::U((e) as usize)].hh_b1()
                                                    < __av_mem[crate::ix::U((t) as usize)].hh_b1())
                                                    && (__av_mem[crate::ix::U(
                                                        ((t).wrapping_add(3i32)) as usize,
                                                    )]
                                                    .int()
                                                        != 0i32))
                                                {
                                                    {
                                                        {
                                                            let __v384 = __av_mem[crate::ix::U(
                                                                ((t).wrapping_add(3i32)) as usize,
                                                            )]
                                                            .int();
                                                            __av_mem[crate::ix::U(
                                                                ((e).wrapping_add(3i32)) as usize,
                                                            )]
                                                            .set_int(__v384);
                                                        }
                                                        {
                                                            let __v385 = __av_mem
                                                                [crate::ix::U((t) as usize)]
                                                            .hh_b1();
                                                            __av_mem[crate::ix::U((e) as usize)]
                                                                .set_hh_b1(__v385);
                                                        }
                                                    }
                                                }
                                            }
                                            self.delete_glue_ref(t);
                                            if (__av_mem
                                                [crate::ix::U(((e).wrapping_add(2i32)) as usize)]
                                            .int()
                                                == 0i32)
                                            {
                                                __av_mem[crate::ix::U((e) as usize)]
                                                    .set_hh_b0(normal);
                                            }
                                            if (__av_mem
                                                [crate::ix::U(((e).wrapping_add(3i32)) as usize)]
                                            .int()
                                                == 0i32)
                                            {
                                                __av_mem[crate::ix::U((e) as usize)]
                                                    .set_hh_b1(normal);
                                            }
                                        }
                                    }
                                }
                            }
                            // §1793
                            r = o;
                        }
                    }
                    // §1784
                    b = self.arith_error;
                    if (o != expr_none) {
                        continue 'l_continue_b;
                    }
                    if (p != null) {
                        // §1790
                        {
                            f = e;
                            q = p;
                            e = __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].int();
                            t = __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].int();
                            n = __av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].int();
                            s = (__av_mem[crate::ix::U((q) as usize)].hh_b1() / 4i32);
                            r = (__av_mem[crate::ix::U((q) as usize)].hh_b1() % 4i32);
                            l = __av_mem[crate::ix::U((q) as usize)].hh_b0();
                            p = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                            self.free_node(q, expr_node_size);
                            continue 'l_found_b;
                        }
                    }
                    // §1783
                    self.expand_depth_count = (self.expand_depth_count).wrapping_sub(1i32);
                    if b {
                        {
                            {
                                self.dg_mark();
                                if (self.interaction == error_stop_mode) {}
                                if self.file_line_error_style_p {
                                    self.print_file_line();
                                } else {
                                    self.print_nl(264i32);
                                }
                                self.print(1653i32);
                            }
                            {
                                self.help_ptr = 2i32;
                                self.help_line[crate::ix::U((1i32) as usize)] = 2077i32;
                                self.help_line[crate::ix::U((0i32) as usize)] = 1655i32;
                            }
                            self.error();
                            if (l >= glue_val) {
                                {
                                    self.delete_glue_ref(e);
                                    e = zero_glue;
                                    {
                                        let __v386 = (__av_mem[crate::ix::U((e) as usize)].hh_rh())
                                            .wrapping_add(1i32);
                                        __av_mem[crate::ix::U((e) as usize)].set_hh_rh(__v386);
                                    }
                                }
                            } else {
                                e = 0i32;
                            }
                        }
                    }
                    self.arith_error = a;
                    self.cur_val = e;
                    self.cur_val_level = l;
                    break 'l_found_b;
                }
                break 'l_continue_b;
            }
            break 'l_restart_b;
        }
    }

    /// Here we declare two trivial procedures in order to avoid mutually
    /// recursive procedures with parameters.
    /// @<Declare procedures needed for expressions
    // §1788
    pub fn scan_normal_glue(&mut self) {
        self.scan_glue(glue_val);
    }

    /// Here we declare two trivial procedures in order to avoid mutually
    /// recursive procedures with parameters.
    /// @<Declare procedures needed for expressions
    // §1788
    pub fn scan_mu_glue(&mut self) {
        self.scan_glue(mu_val);
    }

    /// Here's a similar procedure that returns a pointer to a rule node. This
    /// routine is called just after \TeX\ has seen \.{\\hrule} or \.{\\vrule};
    /// therefore `cur_cmd` will be either `hrule` or `vrule`. The idea is to store
    /// the default rule dimensions in the node, then to override them if
    /// `\.{height}' or `\.{width}' or `\.{depth}' specifications are
    /// found (in any order).
    // §490
    pub fn scan_rule_spec(&mut self) -> halfword {
        let mut scan_rule_spec: halfword = 0;
        let mut q: halfword = 0; // §490
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        q = self.new_rule();
        if (self.cur_cmd == vrule) {
            __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_int(default_rule);
        } else {
            {
                __av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].set_int(default_rule);
                __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].set_int(0i32);
            }
        }
        'l_reswitch_b: loop {
            if self.scan_keyword(847i32) {
                {
                    self.scan_dimen(false, false, false);
                    {
                        let __v387 = self.cur_val;
                        __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_int(__v387);
                    }
                    continue 'l_reswitch_b;
                }
            }
            if self.scan_keyword(848i32) {
                {
                    self.scan_dimen(false, false, false);
                    {
                        let __v388 = self.cur_val;
                        __av_mem[crate::ix::U(((q).wrapping_add(3i32)) as usize)].set_int(__v388);
                    }
                    continue 'l_reswitch_b;
                }
            }
            if self.scan_keyword(849i32) {
                {
                    self.scan_dimen(false, false, false);
                    {
                        let __v389 = self.cur_val;
                        __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)].set_int(__v389);
                    }
                    continue 'l_reswitch_b;
                }
            }
            scan_rule_spec = q;
            break 'l_reswitch_b;
        }
        scan_rule_spec
    }

    /// The token list (balanced text) created by `scan_general_text` begins
    /// at `link(temp_head)` and ends at `cur_val`.  (If `cur_val=temp_head`,
    /// the list is empty.)
    /// @<Declare \eTeX\ procedures for tok...
    // §1684
    pub fn scan_general_text(&mut self) {
        let mut s: i32 = 0; // §1684
        let mut w: halfword = 0; // §1684
        let mut d: halfword = 0; // §1684
        let mut p: halfword = 0; // §1684
        let mut q: halfword = 0; // §1684
        let mut unbalance: halfword = 0; // §1684
        let mut tt: halfword = 0; // §1684
        let mut c: i32 = 0; // §1684
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_found_f: {
            s = self.scanner_status;
            w = self.warning_index;
            d = self.def_ref;
            self.scanner_status = absorbing;
            self.warning_index = self.cur_cs;
            self.def_ref = self.get_avail();
            {
                let __ix390 = self.def_ref;
                __av_mem[crate::ix::U((__ix390) as usize)].set_hh_lh(null);
            }
            p = self.def_ref;
            self.scan_left_brace();
            unbalance = 1i32;
            while true {
                {
                    'l_done_f: {
                        if (!self.intr_rec_on) {
                            if (!self.bm_rec_on) {
                                while true {
                                    {
                                        if (self.cur_input.state_field != token_list) {
                                            break 'l_done_f;
                                        }
                                        if (self.cur_input.loc_field == null) {
                                            break 'l_done_f;
                                        }
                                        tt = __av_mem
                                            [crate::ix::U((self.cur_input.loc_field) as usize)]
                                        .hh_lh();
                                        if (tt >= cs_token_flag) {
                                            {
                                                c = __av_eqtb[crate::ix::U(
                                                    (((tt).wrapping_sub(4095i32)) - 1) as usize,
                                                )]
                                                .hh_b0();
                                                if (c >= outer_call) {
                                                    break 'l_done_f;
                                                }
                                                if (((c <= car_ret) && (c >= tab_mark))
                                                    && (self.align_state == 0i32))
                                                {
                                                    break 'l_done_f;
                                                }
                                                self.cur_input.loc_field = __av_mem[crate::ix::U(
                                                    (self.cur_input.loc_field) as usize,
                                                )]
                                                .hh_rh();
                                                if self.rs_on {
                                                    if (!(*self.rs_seen.at::<630193>(
                                                        crate::ix::U(
                                                            ((tt).wrapping_sub(4095i32)) as usize,
                                                        ),
                                                    ))) {
                                                        self.flashtex_cs_read(
                                                            (tt).wrapping_sub(4095i32),
                                                        );
                                                    }
                                                }
                                            }
                                        } else {
                                            {
                                                c = (tt / 256i32);
                                                if (c == out_param) {
                                                    break 'l_done_f;
                                                }
                                                if ((c == tab_mark) && (self.align_state == 0i32)) {
                                                    break 'l_done_f;
                                                }
                                                if (tt < right_brace_limit) {
                                                    break 'l_done_f;
                                                }
                                                self.cur_input.loc_field = __av_mem[crate::ix::U(
                                                    (self.cur_input.loc_field) as usize,
                                                )]
                                                .hh_rh();
                                            }
                                        }
                                        {
                                            self.dl_list_token_begin();
                                            q = self.get_avail();
                                            self.dl_token_end();
                                            __av_mem[crate::ix::U((p) as usize)].set_hh_rh(q);
                                            __av_mem[crate::ix::U((q) as usize)].set_hh_lh(tt);
                                            p = q;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    self.get_token();
                    if (self.cur_tok < right_brace_limit) {
                        if (self.cur_cmd < right_brace) {
                            unbalance = (unbalance).wrapping_add(1i32);
                        } else {
                            {
                                unbalance = (unbalance).wrapping_sub(1i32);
                                if (unbalance == 0i32) {
                                    break 'l_found_f;
                                }
                            }
                        }
                    }
                    {
                        self.dl_list_token_begin();
                        q = self.get_avail();
                        self.dl_token_end();
                        __av_mem[crate::ix::U((p) as usize)].set_hh_rh(q);
                        {
                            let __v391 = self.cur_tok;
                            __av_mem[crate::ix::U((q) as usize)].set_hh_lh(__v391);
                        }
                        p = q;
                    }
                }
            }
        }
        q = __av_mem[crate::ix::U((self.def_ref) as usize)].hh_rh();
        {
            {
                let __ix392 = self.def_ref;
                let __v393 = self.avail;
                __av_mem[crate::ix::U((__ix392) as usize)].set_hh_rh(__v393);
            }
            self.avail = self.def_ref;
        }
        if (q == null) {
            self.cur_val = temp_head;
        } else {
            self.cur_val = p;
        }
        __av_mem[crate::ix::U((temp_head) as usize)].set_hh_rh(q);
        self.scanner_status = s;
        self.warning_index = w;
        self.def_ref = d;
    }

    /// @<Declare \eTeX\ procedures for tok...
    // §1754
    pub fn pseudo_start(&mut self) {
        let mut old_setting: i32 = 0; // §1754
        let mut s: str_number = 0; // §1754
        let mut l: pool_pointer = 0; // §1754
        let mut m: pool_pointer = 0; // §1754
        let mut p: halfword = 0; // §1754
        let mut q: halfword = 0; // §1754
        let mut r: halfword = 0; // §1754
        let mut w: four_quarters = four_quarters::default(); // §1754
        let mut nl: i32 = 0; // §1754
        let mut sz: i32 = 0; // §1754
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        self.scan_general_text();
        old_setting = self.selector;
        self.selector = new_string;
        self.token_show(temp_head);
        self.selector = old_setting;
        self.flush_list(__av_mem[crate::ix::U((temp_head) as usize)].hh_rh());
        {
            if ((self.pool_ptr).wrapping_add(1i32) > pool_size) {
                self.overflow(259i32, (pool_size).wrapping_sub(self.init_pool_ptr));
            }
        }
        s = self.make_string();
        // §1755
        self.str_pool[crate::ix::U((self.pool_ptr) as usize)] = 32i32;
        l = (*self.str_start.at::<500001>(crate::ix::U((s) as usize)));
        nl = __av_eqtb[crate::ix::U(((29326i32) - 1) as usize)].int();
        p = self.get_avail();
        q = p;
        while (l < self.pool_ptr) {
            {
                m = l;
                while ((l < self.pool_ptr)
                    && ((*self.str_pool.at::<6250001>(crate::ix::U((l) as usize))) != nl))
                {
                    l = (l).wrapping_add(1i32);
                }
                sz = (((l).wrapping_sub(m)).wrapping_add(7i32) / 4i32);
                if (sz == 1i32) {
                    sz = 2i32;
                }
                r = self.get_node(sz);
                __av_mem[crate::ix::U((q) as usize)].set_hh_rh(r);
                q = r;
                __av_mem[crate::ix::U((q) as usize)].set_hh_lh(sz);
                while (sz > 2i32) {
                    {
                        sz = (sz).wrapping_sub(1i32);
                        r = (r).wrapping_add(1i32);
                        {
                            let __v394 = (*self.str_pool.at::<6250001>(crate::ix::U((m) as usize)));
                            w.set_b0(__v394);
                        }
                        {
                            let __v395 = (*self
                                .str_pool
                                .at::<6250001>(crate::ix::U(((m).wrapping_add(1i32)) as usize)));
                            w.set_b1(__v395);
                        }
                        {
                            let __v396 = (*self
                                .str_pool
                                .at::<6250001>(crate::ix::U(((m).wrapping_add(2i32)) as usize)));
                            w.set_b2(__v396);
                        }
                        {
                            let __v397 = (*self
                                .str_pool
                                .at::<6250001>(crate::ix::U(((m).wrapping_add(3i32)) as usize)));
                            w.set_b3(__v397);
                        }
                        __av_mem[crate::ix::U((r) as usize)].set_qqqq(w);
                        m = (m).wrapping_add(4i32);
                    }
                }
                w.set_b0(32i32);
                w.set_b1(32i32);
                w.set_b2(32i32);
                w.set_b3(32i32);
                if (l > m) {
                    {
                        {
                            let __v398 = (*self.str_pool.at::<6250001>(crate::ix::U((m) as usize)));
                            w.set_b0(__v398);
                        }
                        if (l > (m).wrapping_add(1i32)) {
                            {
                                {
                                    let __v399 = (*self.str_pool.at::<6250001>(crate::ix::U(
                                        ((m).wrapping_add(1i32)) as usize,
                                    )));
                                    w.set_b1(__v399);
                                }
                                if (l > (m).wrapping_add(2i32)) {
                                    {
                                        {
                                            let __v400 = (*self.str_pool.at::<6250001>(
                                                crate::ix::U(((m).wrapping_add(2i32)) as usize),
                                            ));
                                            w.set_b2(__v400);
                                        }
                                        if (l > (m).wrapping_add(3i32)) {
                                            {
                                                let __v401 = (*self.str_pool.at::<6250001>(
                                                    crate::ix::U(((m).wrapping_add(3i32)) as usize),
                                                ));
                                                w.set_b3(__v401);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                __av_mem[crate::ix::U(((r).wrapping_add(1i32)) as usize)].set_qqqq(w);
                if ((*self.str_pool.at::<6250001>(crate::ix::U((l) as usize))) == nl) {
                    l = (l).wrapping_add(1i32);
                }
            }
        }
        {
            let __v402 = __av_mem[crate::ix::U((p) as usize)].hh_rh();
            __av_mem[crate::ix::U((p) as usize)].set_hh_lh(__v402);
        }
        {
            let __v403 = self.pseudo_files;
            __av_mem[crate::ix::U((p) as usize)].set_hh_rh(__v403);
        }
        self.pseudo_files = p;
        // §1754
        {
            self.str_ptr = (self.str_ptr).wrapping_sub(1i32);
            self.pool_ptr = (*self
                .str_start
                .at::<500001>(crate::ix::U((self.str_ptr) as usize)));
        }
        // §1756
        self.begin_file_reading();
        self.line = 0i32;
        self.cur_input.limit_field = self.cur_input.start_field;
        self.cur_input.loc_field = (self.cur_input.limit_field).wrapping_add(1i32);
        if (__av_eqtb[crate::ix::U(((29382i32) - 1) as usize)].int() > 0i32) {
            {
                if (self.term_offset > (self.max_print_line).wrapping_sub(3i32)) {
                    self.print_ln();
                } else {
                    if ((self.term_offset > 0i32) || (self.file_offset > 0i32)) {
                        self.print_char(32i32);
                    }
                }
                self.cur_input.name_field = 19i32;
                self.print(2060i32);
                self.open_parens = (self.open_parens).wrapping_add(1i32);
                crate::system::break_out(&mut self.term_out);
            }
        } else {
            {
                self.cur_input.name_field = 18i32;
                // §1915
                {
                    self.cur_input.synctex_tag_field = 0i32;
                    self.cur_input.synctex_node_tag_field = 0i32;
                }
            }
        }
    }

    /// \[27] Building token lists.
    /// The token lists for macros and for other things like \.{\\mark} and \.{\\output}
    /// and \.{\\write} are produced by a procedure called `scan_toks`.
    /// Before we get into the details of `scan_toks`, let's consider a much
    /// simpler task, that of converting the current string into a token list.
    /// The `str_toks` function does this; it classifies spaces as type `spacer`
    /// and everything else as type `other_char`.
    /// The token list created by `str_toks` begins at `link(temp_head)` and ends
    /// at the value `p` that is returned. (If `p=temp_head`, the list is empty.)
    // §491
    pub fn str_toks(&mut self, mut b: pool_pointer) -> halfword {
        let mut str_toks: halfword = 0;
        let mut p: halfword = 0; // §491
        let mut q: halfword = 0; // §491
        let mut t: halfword = 0; // §491
        let mut k: pool_pointer = 0; // §491
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        {
            if ((self.pool_ptr).wrapping_add(1i32) > pool_size) {
                self.overflow(259i32, (pool_size).wrapping_sub(self.init_pool_ptr));
            }
        }
        p = temp_head;
        __av_mem[crate::ix::U((p) as usize)].set_hh_rh(null);
        k = b;
        while (k < self.pool_ptr) {
            {
                t = (*self.str_pool.at::<6250001>(crate::ix::U((k) as usize)));
                if (t == 32i32) {
                    t = space_token;
                } else {
                    t = (other_token).wrapping_add(t);
                }
                {
                    self.dl_list_token_begin();
                    {
                        q = self.avail;
                        if (q == null) {
                            q = self.get_avail();
                        } else {
                            {
                                self.avail = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                                __av_mem[crate::ix::U((q) as usize)].set_hh_rh(null);
                                self.dl_new_node(q);
                            }
                        }
                    }
                    self.dl_token_end();
                    __av_mem[crate::ix::U((p) as usize)].set_hh_rh(q);
                    __av_mem[crate::ix::U((q) as usize)].set_hh_lh(t);
                    p = q;
                }
                k = (k).wrapping_add(1i32);
            }
        }
        self.pool_ptr = b;
        str_toks = p;
        str_toks
    }

    /// The main reason for wanting `str_toks` is the next function,
    /// `the_toks`, which has similar input/output characteristics.
    /// This procedure is supposed to scan something like `\.{\\skip\\count12}',
    /// i.e., whatever can follow `\.{\\the}', and it constructs a token list
    /// containing something like `\.{-3.0pt minus 0.5fill}'.
    // §492
    pub fn the_toks(&mut self) -> halfword {
        let mut the_toks: halfword = 0;
        let mut old_setting: i32 = 0; // §492
        let mut p: halfword = 0; // §492
        let mut q: halfword = 0; // §492
        let mut r: halfword = 0; // §492
        let mut b: pool_pointer = 0; // §492
        let mut c: small_number = 0; // §492
        let mut ls_mine: bool = false; // §492
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            ls_mine = self.ls_the_take();
            // §1689
            if (((self.cur_chr) % 2) != 0) {
                {
                    c = self.cur_chr;
                    self.scan_general_text();
                    if (c == 1i32) {
                        the_toks = self.cur_val;
                    } else {
                        {
                            old_setting = self.selector;
                            self.selector = new_string;
                            b = self.pool_ptr;
                            p = self.get_avail();
                            {
                                let __v404 = __av_mem[crate::ix::U((temp_head) as usize)].hh_rh();
                                __av_mem[crate::ix::U((p) as usize)].set_hh_rh(__v404);
                            }
                            self.token_show(p);
                            self.flush_list(p);
                            self.selector = old_setting;
                            the_toks = self.str_toks(b);
                        }
                    }
                    break 'l_exit_f;
                }
            }
            // §492
            self.get_x_token();
            if ls_mine {
                self.ls_the_direct();
            }
            self.scan_something_internal(tok_val, false);
            if (self.cur_val_level >= ident_val) {
                // §493
                {
                    p = temp_head;
                    __av_mem[crate::ix::U((p) as usize)].set_hh_rh(null);
                    if (self.cur_val_level == ident_val) {
                        {
                            self.dl_list_token_begin();
                            q = self.get_avail();
                            self.dl_token_end();
                            __av_mem[crate::ix::U((p) as usize)].set_hh_rh(q);
                            {
                                let __v405 = (cs_token_flag).wrapping_add(self.cur_val);
                                __av_mem[crate::ix::U((q) as usize)].set_hh_lh(__v405);
                            }
                            p = q;
                        }
                    } else {
                        if (self.cur_val != null) {
                            {
                                r = __av_mem[crate::ix::U((self.cur_val) as usize)].hh_rh();
                                while (r != null) {
                                    {
                                        {
                                            self.dl_list_token_begin();
                                            {
                                                q = self.avail;
                                                if (q == null) {
                                                    q = self.get_avail();
                                                } else {
                                                    {
                                                        self.avail = __av_mem
                                                            [crate::ix::U((q) as usize)]
                                                        .hh_rh();
                                                        __av_mem[crate::ix::U((q) as usize)]
                                                            .set_hh_rh(null);
                                                        self.dl_new_node(q);
                                                    }
                                                }
                                            }
                                            self.dl_token_end();
                                            __av_mem[crate::ix::U((p) as usize)].set_hh_rh(q);
                                            {
                                                let __v406 =
                                                    __av_mem[crate::ix::U((r) as usize)].hh_lh();
                                                __av_mem[crate::ix::U((q) as usize)]
                                                    .set_hh_lh(__v406);
                                            }
                                            p = q;
                                        }
                                        r = __av_mem[crate::ix::U((r) as usize)].hh_rh();
                                    }
                                }
                            }
                        }
                    }
                    the_toks = p;
                }
            } else {
                // §492
                {
                    old_setting = self.selector;
                    self.selector = new_string;
                    b = self.pool_ptr;
                    match self.cur_val_level {
                        int_val => {
                            self.print_int(((self.cur_val) as i64));
                        }
                        dimen_val => {
                            self.print_scaled(self.cur_val);
                            self.print(312i32);
                        }
                        glue_val => {
                            self.print_spec(self.cur_val, 312i32);
                            self.delete_glue_ref(self.cur_val);
                        }
                        mu_val => {
                            self.print_spec(self.cur_val, 344i32);
                            self.delete_glue_ref(self.cur_val);
                        }
                        _ => {}
                    }
                    self.selector = old_setting;
                    the_toks = self.str_toks(b);
                }
            }
        }
        the_toks
    }

    /// Here's part of the `expand` subroutine that we are now ready to complete:
    // §494
    pub fn ins_the_toks(&mut self) {
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        {
            let __v407 = self.the_toks();
            __av_mem[crate::ix::U((garbage) as usize)].set_hh_rh(__v407);
        }
        self.begin_token_list(
            __av_mem[crate::ix::U((temp_head) as usize)].hh_rh(),
            inserted,
        );
    }

    /// The procedure `conv_toks` uses `str_toks` to insert the token list
    /// for `convert` functions into the scanner; `\.{\\outer}' control sequences
    /// are allowed to follow `\.{\\string}' and `\.{\\meaning}'.
    /// The extra temp string `u` is needed because `pdf_scan_ext_toks` incorporates
    /// any pending string in its output. In order to save such a pending string,
    /// we have to create a temporary string that is destroyed immediately after.
    // §497
    pub fn conv_toks(&mut self) {
        let mut old_setting: i32 = 0; // §497
        let mut p: halfword = 0; // §497
        let mut q: halfword = 0; // §497
        let mut c: i32 = 0; // §497
        let mut save_scanner_status: small_number = 0; // §497
        let mut save_def_ref: halfword = 0; // §497
        let mut save_warning_index: halfword = 0; // §497
        let mut booltemp: bool = false; // §497
        let mut i: i32 = 0; // §497
        let mut j: i32 = 0; // §497
        let mut b: pool_pointer = 0; // §497
        let mut s: str_number = 0; // §497
        let mut t: str_number = 0; // §497
        let mut u: str_number = 0; // §497
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            c = self.cur_chr;
            u = 0i32;
            // §498
            match c {
                number_code | roman_numeral_code => {
                    self.scan_int();
                }
                string_code | meaning_code => {
                    save_scanner_status = self.scanner_status;
                    self.scanner_status = normal;
                    self.get_token();
                    self.scanner_status = save_scanner_status;
                }
                font_name_code => {
                    self.scan_font_ident();
                }
                eTeX_revision_code => {}
                expanded_code => {
                    save_scanner_status = self.scanner_status;
                    save_warning_index = self.warning_index;
                    save_def_ref = self.def_ref;
                    if ((*self
                        .str_start
                        .at::<500001>(crate::ix::U((self.str_ptr) as usize)))
                        < self.pool_ptr)
                    {
                        u = self.make_string();
                    }
                    self.scan_pdf_ext_toks();
                    self.warning_index = save_warning_index;
                    self.scanner_status = save_scanner_status;
                    self.begin_token_list(
                        __av_mem[crate::ix::U((self.def_ref) as usize)].hh_rh(),
                        inserted,
                    );
                    {
                        {
                            let __ix408 = self.def_ref;
                            let __v409 = self.avail;
                            __av_mem[crate::ix::U((__ix408) as usize)].set_hh_rh(__v409);
                        }
                        self.avail = self.def_ref;
                    }
                    self.def_ref = save_def_ref;
                    if (u != 0i32) {
                        {
                            self.str_ptr = (self.str_ptr).wrapping_sub(1i32);
                            u = 0i32;
                        }
                    }
                    break 'l_exit_f;
                }
                pdftex_revision_code => {}
                pdftex_banner_code => {}
                pdf_font_name_code | pdf_font_objnum_code | pdf_font_size_code => {
                    self.scan_font_ident();
                    if (self.cur_val == null_font) {
                        self.pdf_error(604i32, 884i32);
                    }
                    if (c != pdf_font_size_code) {
                        {
                            self.pdf_check_vf_cur_val();
                            if (!(*self
                                .font_used
                                .at::<9001>(crate::ix::U((self.cur_val) as usize))))
                            {
                                self.pdf_init_font_cur_val();
                            }
                        }
                    }
                }
                pdf_page_ref_code => {
                    self.scan_int();
                    if (self.cur_val <= 0i32) {
                        self.pdf_error(885i32, 886i32);
                    }
                }
                left_margin_kern_code | right_margin_kern_code => {
                    self.scan_register_num();
                    {
                        if self.bm_rec_on {
                            self.flashtex_bm_box(self.cur_val);
                        }
                        if (self.cur_val < 256i32) {
                            p = __av_eqtb[crate::ix::U(
                                (((box_base).wrapping_add(self.cur_val)) - 1) as usize,
                            )]
                            .hh_rh();
                        } else {
                            {
                                self.find_sa_element(box_val, self.cur_val, false);
                                if (self.cur_ptr == null) {
                                    p = null;
                                } else {
                                    p = __av_mem[crate::ix::U(
                                        ((self.cur_ptr).wrapping_add(1i32)) as usize,
                                    )]
                                    .hh_rh();
                                }
                            }
                        }
                    }
                    if ((p == null) || (__av_mem[crate::ix::U((p) as usize)].hh_b0() != hlist_node))
                    {
                        self.pdf_error(887i32, 888i32);
                    }
                }
                pdf_xform_name_code => {
                    self.scan_int();
                    self.pdf_check_obj(obj_type_xform, self.cur_val);
                }
                pdf_escape_string_code => {
                    save_scanner_status = self.scanner_status;
                    save_warning_index = self.warning_index;
                    save_def_ref = self.def_ref;
                    if ((*self
                        .str_start
                        .at::<500001>(crate::ix::U((self.str_ptr) as usize)))
                        < self.pool_ptr)
                    {
                        u = self.make_string();
                    }
                    self.scan_pdf_ext_toks();
                    s = self.tokens_to_string(self.def_ref);
                    self.delete_token_ref(self.def_ref);
                    self.def_ref = save_def_ref;
                    self.warning_index = save_warning_index;
                    self.scanner_status = save_scanner_status;
                    b = self.pool_ptr;
                    self.escapestring((*self.str_start.at::<500001>(crate::ix::U((s) as usize))));
                    {
                        let __v410 = self.str_toks(b);
                        __av_mem[crate::ix::U((garbage) as usize)].set_hh_rh(__v410);
                    }
                    self.flush_str(s);
                    self.begin_token_list(
                        __av_mem[crate::ix::U((temp_head) as usize)].hh_rh(),
                        inserted,
                    );
                    if (u != 0i32) {
                        {
                            self.str_ptr = (self.str_ptr).wrapping_sub(1i32);
                            u = 0i32;
                        }
                    }
                    break 'l_exit_f;
                }
                pdf_escape_name_code => {
                    save_scanner_status = self.scanner_status;
                    save_warning_index = self.warning_index;
                    save_def_ref = self.def_ref;
                    if ((*self
                        .str_start
                        .at::<500001>(crate::ix::U((self.str_ptr) as usize)))
                        < self.pool_ptr)
                    {
                        u = self.make_string();
                    }
                    self.scan_pdf_ext_toks();
                    s = self.tokens_to_string(self.def_ref);
                    self.delete_token_ref(self.def_ref);
                    self.def_ref = save_def_ref;
                    self.warning_index = save_warning_index;
                    self.scanner_status = save_scanner_status;
                    b = self.pool_ptr;
                    self.escapename((*self.str_start.at::<500001>(crate::ix::U((s) as usize))));
                    {
                        let __v411 = self.str_toks(b);
                        __av_mem[crate::ix::U((garbage) as usize)].set_hh_rh(__v411);
                    }
                    self.flush_str(s);
                    self.begin_token_list(
                        __av_mem[crate::ix::U((temp_head) as usize)].hh_rh(),
                        inserted,
                    );
                    if (u != 0i32) {
                        {
                            self.str_ptr = (self.str_ptr).wrapping_sub(1i32);
                            u = 0i32;
                        }
                    }
                    break 'l_exit_f;
                }
                pdf_escape_hex_code => {
                    save_scanner_status = self.scanner_status;
                    save_warning_index = self.warning_index;
                    save_def_ref = self.def_ref;
                    if ((*self
                        .str_start
                        .at::<500001>(crate::ix::U((self.str_ptr) as usize)))
                        < self.pool_ptr)
                    {
                        u = self.make_string();
                    }
                    self.scan_pdf_ext_toks();
                    s = self.tokens_to_string(self.def_ref);
                    self.delete_token_ref(self.def_ref);
                    self.def_ref = save_def_ref;
                    self.warning_index = save_warning_index;
                    self.scanner_status = save_scanner_status;
                    b = self.pool_ptr;
                    self.escapehex((*self.str_start.at::<500001>(crate::ix::U((s) as usize))));
                    {
                        let __v412 = self.str_toks(b);
                        __av_mem[crate::ix::U((garbage) as usize)].set_hh_rh(__v412);
                    }
                    self.flush_str(s);
                    self.begin_token_list(
                        __av_mem[crate::ix::U((temp_head) as usize)].hh_rh(),
                        inserted,
                    );
                    if (u != 0i32) {
                        {
                            self.str_ptr = (self.str_ptr).wrapping_sub(1i32);
                            u = 0i32;
                        }
                    }
                    break 'l_exit_f;
                }
                pdf_unescape_hex_code => {
                    save_scanner_status = self.scanner_status;
                    save_warning_index = self.warning_index;
                    save_def_ref = self.def_ref;
                    if ((*self
                        .str_start
                        .at::<500001>(crate::ix::U((self.str_ptr) as usize)))
                        < self.pool_ptr)
                    {
                        u = self.make_string();
                    }
                    self.scan_pdf_ext_toks();
                    s = self.tokens_to_string(self.def_ref);
                    self.delete_token_ref(self.def_ref);
                    self.def_ref = save_def_ref;
                    self.warning_index = save_warning_index;
                    self.scanner_status = save_scanner_status;
                    b = self.pool_ptr;
                    self.unescapehex((*self.str_start.at::<500001>(crate::ix::U((s) as usize))));
                    {
                        let __v413 = self.str_toks(b);
                        __av_mem[crate::ix::U((garbage) as usize)].set_hh_rh(__v413);
                    }
                    self.flush_str(s);
                    self.begin_token_list(
                        __av_mem[crate::ix::U((temp_head) as usize)].hh_rh(),
                        inserted,
                    );
                    if (u != 0i32) {
                        {
                            self.str_ptr = (self.str_ptr).wrapping_sub(1i32);
                            u = 0i32;
                        }
                    }
                    break 'l_exit_f;
                }
                pdf_creation_date_code => {
                    b = self.pool_ptr;
                    self.getcreationdate();
                    {
                        let __v414 = self.str_toks(b);
                        __av_mem[crate::ix::U((garbage) as usize)].set_hh_rh(__v414);
                    }
                    self.begin_token_list(
                        __av_mem[crate::ix::U((temp_head) as usize)].hh_rh(),
                        inserted,
                    );
                    break 'l_exit_f;
                }
                pdf_file_mod_date_code => {
                    save_scanner_status = self.scanner_status;
                    save_warning_index = self.warning_index;
                    save_def_ref = self.def_ref;
                    if ((*self
                        .str_start
                        .at::<500001>(crate::ix::U((self.str_ptr) as usize)))
                        < self.pool_ptr)
                    {
                        u = self.make_string();
                    }
                    self.scan_pdf_ext_toks();
                    s = self.tokens_to_string(self.def_ref);
                    self.delete_token_ref(self.def_ref);
                    self.def_ref = save_def_ref;
                    self.warning_index = save_warning_index;
                    self.scanner_status = save_scanner_status;
                    b = self.pool_ptr;
                    self.getfilemoddate(s);
                    {
                        let __v415 = self.str_toks(b);
                        __av_mem[crate::ix::U((garbage) as usize)].set_hh_rh(__v415);
                    }
                    self.flush_str(s);
                    self.begin_token_list(
                        __av_mem[crate::ix::U((temp_head) as usize)].hh_rh(),
                        inserted,
                    );
                    if (u != 0i32) {
                        {
                            self.str_ptr = (self.str_ptr).wrapping_sub(1i32);
                            u = 0i32;
                        }
                    }
                    break 'l_exit_f;
                }
                pdf_file_size_code => {
                    save_scanner_status = self.scanner_status;
                    save_warning_index = self.warning_index;
                    save_def_ref = self.def_ref;
                    if ((*self
                        .str_start
                        .at::<500001>(crate::ix::U((self.str_ptr) as usize)))
                        < self.pool_ptr)
                    {
                        u = self.make_string();
                    }
                    self.scan_pdf_ext_toks();
                    s = self.tokens_to_string(self.def_ref);
                    self.delete_token_ref(self.def_ref);
                    self.def_ref = save_def_ref;
                    self.warning_index = save_warning_index;
                    self.scanner_status = save_scanner_status;
                    b = self.pool_ptr;
                    self.getfilesize(s);
                    {
                        let __v416 = self.str_toks(b);
                        __av_mem[crate::ix::U((garbage) as usize)].set_hh_rh(__v416);
                    }
                    self.flush_str(s);
                    self.begin_token_list(
                        __av_mem[crate::ix::U((temp_head) as usize)].hh_rh(),
                        inserted,
                    );
                    if (u != 0i32) {
                        {
                            self.str_ptr = (self.str_ptr).wrapping_sub(1i32);
                            u = 0i32;
                        }
                    }
                    break 'l_exit_f;
                }
                pdf_mdfive_sum_code => {
                    save_scanner_status = self.scanner_status;
                    save_warning_index = self.warning_index;
                    save_def_ref = self.def_ref;
                    if ((*self
                        .str_start
                        .at::<500001>(crate::ix::U((self.str_ptr) as usize)))
                        < self.pool_ptr)
                    {
                        u = self.make_string();
                    }
                    booltemp = self.scan_keyword(889i32);
                    self.scan_pdf_ext_toks();
                    s = self.tokens_to_string(self.def_ref);
                    self.delete_token_ref(self.def_ref);
                    self.def_ref = save_def_ref;
                    self.warning_index = save_warning_index;
                    self.scanner_status = save_scanner_status;
                    b = self.pool_ptr;
                    self.getmd5sum(s, booltemp);
                    {
                        let __v417 = self.str_toks(b);
                        __av_mem[crate::ix::U((garbage) as usize)].set_hh_rh(__v417);
                    }
                    self.flush_str(s);
                    self.begin_token_list(
                        __av_mem[crate::ix::U((temp_head) as usize)].hh_rh(),
                        inserted,
                    );
                    if (u != 0i32) {
                        {
                            self.str_ptr = (self.str_ptr).wrapping_sub(1i32);
                            u = 0i32;
                        }
                    }
                    break 'l_exit_f;
                }
                pdf_file_dump_code => {
                    save_scanner_status = self.scanner_status;
                    save_warning_index = self.warning_index;
                    save_def_ref = self.def_ref;
                    if ((*self
                        .str_start
                        .at::<500001>(crate::ix::U((self.str_ptr) as usize)))
                        < self.pool_ptr)
                    {
                        u = self.make_string();
                    }
                    self.cur_val = 0i32;
                    if self.scan_keyword(890i32) {
                        {
                            self.scan_int();
                            if (self.cur_val < 0i32) {
                                {
                                    {
                                        self.dg_mark();
                                        if (self.interaction == error_stop_mode) {}
                                        if self.file_line_error_style_p {
                                            self.print_file_line();
                                        } else {
                                            self.print_nl(264i32);
                                        }
                                        self.print(891i32);
                                    }
                                    {
                                        self.help_ptr = 2i32;
                                        self.help_line[crate::ix::U((1i32) as usize)] = 892i32;
                                        self.help_line[crate::ix::U((0i32) as usize)] = 801i32;
                                    }
                                    self.int_error(self.cur_val);
                                    self.cur_val = 0i32;
                                }
                            }
                        }
                    }
                    i = self.cur_val;
                    self.cur_val = 0i32;
                    if self.scan_keyword(893i32) {
                        {
                            self.scan_int();
                            if (self.cur_val < 0i32) {
                                {
                                    {
                                        self.dg_mark();
                                        if (self.interaction == error_stop_mode) {}
                                        if self.file_line_error_style_p {
                                            self.print_file_line();
                                        } else {
                                            self.print_nl(264i32);
                                        }
                                        self.print(894i32);
                                    }
                                    {
                                        self.help_ptr = 2i32;
                                        self.help_line[crate::ix::U((1i32) as usize)] = 895i32;
                                        self.help_line[crate::ix::U((0i32) as usize)] = 801i32;
                                    }
                                    self.int_error(self.cur_val);
                                    self.cur_val = 0i32;
                                }
                            }
                        }
                    }
                    j = self.cur_val;
                    self.scan_pdf_ext_toks();
                    s = self.tokens_to_string(self.def_ref);
                    self.delete_token_ref(self.def_ref);
                    self.def_ref = save_def_ref;
                    self.warning_index = save_warning_index;
                    self.scanner_status = save_scanner_status;
                    b = self.pool_ptr;
                    self.getfiledump(s, i, j);
                    {
                        let __v418 = self.str_toks(b);
                        __av_mem[crate::ix::U((garbage) as usize)].set_hh_rh(__v418);
                    }
                    self.flush_str(s);
                    self.begin_token_list(
                        __av_mem[crate::ix::U((temp_head) as usize)].hh_rh(),
                        inserted,
                    );
                    if (u != 0i32) {
                        {
                            self.str_ptr = (self.str_ptr).wrapping_sub(1i32);
                            u = 0i32;
                        }
                    }
                    break 'l_exit_f;
                }
                pdf_match_code => {
                    save_scanner_status = self.scanner_status;
                    save_warning_index = self.warning_index;
                    save_def_ref = self.def_ref;
                    if ((*self
                        .str_start
                        .at::<500001>(crate::ix::U((self.str_ptr) as usize)))
                        < self.pool_ptr)
                    {
                        u = self.make_string();
                    }
                    booltemp = self.scan_keyword(896i32);
                    i = (1i32).wrapping_neg();
                    if self.scan_keyword(897i32) {
                        {
                            self.scan_int();
                            i = self.cur_val;
                        }
                    }
                    self.scan_pdf_ext_toks();
                    s = self.tokens_to_string(self.def_ref);
                    self.delete_token_ref(self.def_ref);
                    self.scan_pdf_ext_toks();
                    t = self.tokens_to_string(self.def_ref);
                    self.delete_token_ref(self.def_ref);
                    self.def_ref = save_def_ref;
                    self.warning_index = save_warning_index;
                    self.scanner_status = save_scanner_status;
                    b = self.pool_ptr;
                    self.matchstrings(s, t, i, booltemp);
                    {
                        let __v419 = self.str_toks(b);
                        __av_mem[crate::ix::U((garbage) as usize)].set_hh_rh(__v419);
                    }
                    self.flush_str(t);
                    self.flush_str(s);
                    self.begin_token_list(
                        __av_mem[crate::ix::U((temp_head) as usize)].hh_rh(),
                        inserted,
                    );
                    if (u != 0i32) {
                        {
                            self.str_ptr = (self.str_ptr).wrapping_sub(1i32);
                            u = 0i32;
                        }
                    }
                    break 'l_exit_f;
                }
                pdf_last_match_code => {
                    self.scan_int();
                    if (self.cur_val < 0i32) {
                        {
                            {
                                self.dg_mark();
                                if (self.interaction == error_stop_mode) {}
                                if self.file_line_error_style_p {
                                    self.print_file_line();
                                } else {
                                    self.print_nl(264i32);
                                }
                                self.print(898i32);
                            }
                            {
                                self.help_ptr = 2i32;
                                self.help_line[crate::ix::U((1i32) as usize)] = 899i32;
                                self.help_line[crate::ix::U((0i32) as usize)] = 801i32;
                            }
                            self.int_error(self.cur_val);
                            self.cur_val = 0i32;
                        }
                    }
                    b = self.pool_ptr;
                    self.getmatch(self.cur_val);
                    {
                        let __v420 = self.str_toks(b);
                        __av_mem[crate::ix::U((garbage) as usize)].set_hh_rh(__v420);
                    }
                    self.begin_token_list(
                        __av_mem[crate::ix::U((temp_head) as usize)].hh_rh(),
                        inserted,
                    );
                    break 'l_exit_f;
                }
                pdf_strcmp_code => {
                    save_scanner_status = self.scanner_status;
                    save_warning_index = self.warning_index;
                    save_def_ref = self.def_ref;
                    if ((*self
                        .str_start
                        .at::<500001>(crate::ix::U((self.str_ptr) as usize)))
                        < self.pool_ptr)
                    {
                        u = self.make_string();
                    }
                    self.compare_strings();
                    self.def_ref = save_def_ref;
                    self.warning_index = save_warning_index;
                    self.scanner_status = save_scanner_status;
                    if (u != 0i32) {
                        {
                            self.str_ptr = (self.str_ptr).wrapping_sub(1i32);
                            u = 0i32;
                        }
                    }
                }
                pdf_colorstack_init_code => {
                    booltemp = self.scan_keyword(900i32);
                    if self.scan_keyword(901i32) {
                        self.cur_val = direct_always;
                    } else {
                        if self.scan_keyword(900i32) {
                            self.cur_val = direct_page;
                        } else {
                            self.cur_val = set_origin;
                        }
                    }
                    save_scanner_status = self.scanner_status;
                    save_warning_index = self.warning_index;
                    save_def_ref = self.def_ref;
                    if ((*self
                        .str_start
                        .at::<500001>(crate::ix::U((self.str_ptr) as usize)))
                        < self.pool_ptr)
                    {
                        u = self.make_string();
                    }
                    self.scan_pdf_ext_toks();
                    s = self.tokens_to_string(self.def_ref);
                    self.delete_token_ref(self.def_ref);
                    self.def_ref = save_def_ref;
                    self.warning_index = save_warning_index;
                    self.scanner_status = save_scanner_status;
                    self.cur_val = self.newcolorstack(s, self.cur_val, booltemp);
                    self.flush_str(s);
                    self.cur_val_level = int_val;
                    if (self.cur_val < 0i32) {
                        {
                            {
                                self.dg_mark();
                                if (self.interaction == error_stop_mode) {}
                                if self.file_line_error_style_p {
                                    self.print_file_line();
                                } else {
                                    self.print_nl(264i32);
                                }
                                self.print(902i32);
                            }
                            {
                                self.help_ptr = 2i32;
                                self.help_line[crate::ix::U((1i32) as usize)] = 903i32;
                                self.help_line[crate::ix::U((0i32) as usize)] = 904i32;
                            }
                            self.error();
                            self.cur_val = 0i32;
                            if (u != 0i32) {
                                {
                                    self.str_ptr = (self.str_ptr).wrapping_sub(1i32);
                                    u = 0i32;
                                }
                            }
                        }
                    }
                }
                job_name_code => {
                    if (self.job_name == 0i32) {
                        self.open_log_file();
                    }
                }
                uniform_deviate_code => {
                    self.scan_int();
                }
                normal_deviate_code => {}
                pdf_insert_ht_code => {
                    self.scan_register_num();
                }
                pdf_ximage_bbox_code => {
                    self.scan_int();
                    self.pdf_check_obj(obj_type_ximage, self.cur_val);
                    i = self.pdf_mem[crate::ix::U(
                        ((self.obj_tab[crate::ix::U((self.cur_val) as usize)].int4)
                            .wrapping_add(4i32)) as usize,
                    )];
                    self.scan_int();
                    j = self.cur_val;
                    if ((j < 1i32) || (j > 4i32)) {
                        self.pdf_error(882i32, 905i32);
                    }
                }
                _ => {}
            }
            // §497
            old_setting = self.selector;
            self.selector = new_string;
            b = self.pool_ptr;
            // §499
            match c {
                number_code => {
                    self.print_int(((self.cur_val) as i64));
                }
                roman_numeral_code => {
                    self.print_roman_int(self.cur_val);
                }
                string_code => {
                    if (self.cur_cs != 0i32) {
                        self.sprint_cs(self.cur_cs);
                    } else {
                        self.print_char(self.cur_chr);
                    }
                }
                meaning_code => {
                    self.print_meaning();
                }
                font_name_code => {
                    self.print(
                        (*self
                            .font_name
                            .at::<9001>(crate::ix::U((self.cur_val) as usize))),
                    );
                    if ((*self
                        .font_size
                        .at::<9001>(crate::ix::U((self.cur_val) as usize)))
                        != (*self
                            .font_dsize
                            .at::<9001>(crate::ix::U((self.cur_val) as usize))))
                    {
                        {
                            self.print(906i32);
                            self.print_scaled(
                                (*self
                                    .font_size
                                    .at::<9001>(crate::ix::U((self.cur_val) as usize))),
                            );
                            self.print(312i32);
                        }
                    }
                }
                eTeX_revision_code => {
                    self.print(eTeX_revision);
                }
                pdftex_revision_code => {
                    self.print(pdftex_revision);
                }
                pdftex_banner_code => {
                    self.print(self.pdftex_banner);
                }
                pdf_font_name_code | pdf_font_objnum_code => {
                    {
                        if (self.pdf_font_num[crate::ix::U((self.cur_val) as usize)] < 0i32) {
                            self.ff = (self.pdf_font_num[crate::ix::U((self.cur_val) as usize)])
                                .wrapping_neg();
                        } else {
                            self.ff = self.cur_val;
                        }
                    }
                    if (c == pdf_font_name_code) {
                        self.print_int(
                            ((self.obj_tab[crate::ix::U(
                                (self.pdf_font_num[crate::ix::U((self.ff) as usize)]) as usize,
                            )]
                            .int0) as i64),
                        );
                    } else {
                        self.print_int(
                            ((self.pdf_font_num[crate::ix::U((self.ff) as usize)]) as i64),
                        );
                    }
                }
                pdf_font_size_code => {
                    self.print_scaled(
                        (*self
                            .font_size
                            .at::<9001>(crate::ix::U((self.cur_val) as usize))),
                    );
                    self.print(312i32);
                }
                pdf_page_ref_code => {
                    {
                        let __a421_0 = ((self.get_obj(obj_type_page, self.cur_val, false)) as i64);
                        self.print_int(__a421_0)
                    };
                }
                left_margin_kern_code => {
                    p = __av_mem[crate::ix::U(((p).wrapping_add(5i32)) as usize)].hh_rh();
                    while ((p != null)
                        && (((!(p >= self.hi_mem_min))
                            && ((((((((((__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                == ins_node)
                                || (__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                    == mark_node))
                                || (__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                    == adjust_node))
                                || (__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                    == penalty_node))
                                || (((__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                    == whatsit_node)
                                    && (__av_mem[crate::ix::U((p) as usize)].hh_b1()
                                        != pdf_refximage_node))
                                    && (__av_mem[crate::ix::U((p) as usize)].hh_b1()
                                        != pdf_refxform_node)))
                                || ((((__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                    == disc_node)
                                    && (__av_mem[crate::ix::U(
                                        ((p).wrapping_add(1i32)) as usize,
                                    )]
                                    .hh_lh()
                                        == null))
                                    && (__av_mem
                                        [crate::ix::U(((p).wrapping_add(1i32)) as usize)]
                                    .hh_rh()
                                        == null))
                                    && (__av_mem[crate::ix::U((p) as usize)].hh_b1()
                                        == 0i32)))
                                || ((__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                    == math_node)
                                    && (__av_mem
                                        [crate::ix::U(((p).wrapping_add(1i32)) as usize)]
                                    .int()
                                        == 0i32)))
                                || ((__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                    == kern_node)
                                    && (((__av_mem
                                        [crate::ix::U(((p).wrapping_add(1i32)) as usize)]
                                    .int()
                                        == 0i32)
                                        || (__av_mem[crate::ix::U((p) as usize)].hh_b1()
                                            == normal))
                                        || (__av_mem[crate::ix::U((p) as usize)].hh_b1()
                                            == auto_kern))))
                                || ((__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                    == glue_node)
                                    && (__av_mem
                                        [crate::ix::U(((p).wrapping_add(1i32)) as usize)]
                                    .hh_lh()
                                        == zero_glue)))
                                || (((((__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                    == hlist_node)
                                    && (__av_mem
                                        [crate::ix::U(((p).wrapping_add(1i32)) as usize)]
                                    .int()
                                        == 0i32))
                                    && (__av_mem
                                        [crate::ix::U(((p).wrapping_add(3i32)) as usize)]
                                    .int()
                                        == 0i32))
                                    && (__av_mem
                                        [crate::ix::U(((p).wrapping_add(2i32)) as usize)]
                                    .int()
                                        == 0i32))
                                    && (__av_mem
                                        [crate::ix::U(((p).wrapping_add(5i32)) as usize)]
                                    .hh_rh()
                                        == null))))
                            || (((!(p >= self.hi_mem_min))
                                && (__av_mem[crate::ix::U((p) as usize)].hh_b0() == glue_node))
                                && (__av_mem[crate::ix::U((p) as usize)].hh_b1() == 8i32))))
                    {
                        p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                    }
                    if ((((p != null) && (!(p >= self.hi_mem_min)))
                        && (__av_mem[crate::ix::U((p) as usize)].hh_b0() == margin_kern_node))
                        && (__av_mem[crate::ix::U((p) as usize)].hh_b1() == left_side))
                    {
                        self.print_scaled(
                            __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].int(),
                        );
                    } else {
                        self.print(48i32);
                    }
                    self.print(312i32);
                }
                right_margin_kern_code => {
                    q = __av_mem[crate::ix::U(((p).wrapping_add(5i32)) as usize)].hh_rh();
                    p = self.prev_rightmost(q, null);
                    while ((p != null)
                        && (((!(p >= self.hi_mem_min))
                            && ((((((((((__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                == ins_node)
                                || (__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                    == mark_node))
                                || (__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                    == adjust_node))
                                || (__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                    == penalty_node))
                                || (((__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                    == whatsit_node)
                                    && (__av_mem[crate::ix::U((p) as usize)].hh_b1()
                                        != pdf_refximage_node))
                                    && (__av_mem[crate::ix::U((p) as usize)].hh_b1()
                                        != pdf_refxform_node)))
                                || ((((__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                    == disc_node)
                                    && (__av_mem[crate::ix::U(
                                        ((p).wrapping_add(1i32)) as usize,
                                    )]
                                    .hh_lh()
                                        == null))
                                    && (__av_mem
                                        [crate::ix::U(((p).wrapping_add(1i32)) as usize)]
                                    .hh_rh()
                                        == null))
                                    && (__av_mem[crate::ix::U((p) as usize)].hh_b1()
                                        == 0i32)))
                                || ((__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                    == math_node)
                                    && (__av_mem
                                        [crate::ix::U(((p).wrapping_add(1i32)) as usize)]
                                    .int()
                                        == 0i32)))
                                || ((__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                    == kern_node)
                                    && (((__av_mem
                                        [crate::ix::U(((p).wrapping_add(1i32)) as usize)]
                                    .int()
                                        == 0i32)
                                        || (__av_mem[crate::ix::U((p) as usize)].hh_b1()
                                            == normal))
                                        || (__av_mem[crate::ix::U((p) as usize)].hh_b1()
                                            == auto_kern))))
                                || ((__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                    == glue_node)
                                    && (__av_mem
                                        [crate::ix::U(((p).wrapping_add(1i32)) as usize)]
                                    .hh_lh()
                                        == zero_glue)))
                                || (((((__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                    == hlist_node)
                                    && (__av_mem
                                        [crate::ix::U(((p).wrapping_add(1i32)) as usize)]
                                    .int()
                                        == 0i32))
                                    && (__av_mem
                                        [crate::ix::U(((p).wrapping_add(3i32)) as usize)]
                                    .int()
                                        == 0i32))
                                    && (__av_mem
                                        [crate::ix::U(((p).wrapping_add(2i32)) as usize)]
                                    .int()
                                        == 0i32))
                                    && (__av_mem
                                        [crate::ix::U(((p).wrapping_add(5i32)) as usize)]
                                    .hh_rh()
                                        == null))))
                            || (((!(p >= self.hi_mem_min))
                                && (__av_mem[crate::ix::U((p) as usize)].hh_b0() == glue_node))
                                && (__av_mem[crate::ix::U((p) as usize)].hh_b1() == 9i32))))
                    {
                        p = self.prev_rightmost(q, p);
                    }
                    if ((((p != null) && (!(p >= self.hi_mem_min)))
                        && (__av_mem[crate::ix::U((p) as usize)].hh_b0() == margin_kern_node))
                        && (__av_mem[crate::ix::U((p) as usize)].hh_b1() == right_side))
                    {
                        self.print_scaled(
                            __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].int(),
                        );
                    } else {
                        self.print(48i32);
                    }
                    self.print(312i32);
                }
                pdf_xform_name_code => {
                    self.print_int(
                        ((self.obj_tab[crate::ix::U((self.cur_val) as usize)].int0) as i64),
                    );
                }
                pdf_strcmp_code => {
                    self.print_int(((self.cur_val) as i64));
                }
                pdf_colorstack_init_code => {
                    self.print_int(((self.cur_val) as i64));
                }
                uniform_deviate_code => {
                    {
                        let __a422_0 = ((self.unif_rand(self.cur_val)) as i64);
                        self.print_int(__a422_0)
                    };
                }
                normal_deviate_code => {
                    {
                        let __a423_0 = ((self.norm_rand()) as i64);
                        self.print_int(__a423_0)
                    };
                }
                pdf_insert_ht_code => {
                    i = self.cur_val;
                    p = page_ins_head;
                    while (i
                        >= __av_mem
                            [crate::ix::U((__av_mem[crate::ix::U((p) as usize)].hh_rh()) as usize)]
                        .hh_b1())
                    {
                        p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                    }
                    if (__av_mem[crate::ix::U((p) as usize)].hh_b1() == i) {
                        self.print_scaled(
                            __av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int(),
                        );
                    } else {
                        self.print(48i32);
                    }
                    self.print(312i32);
                }
                pdf_ximage_bbox_code => {
                    if self.is_pdf_image(i) {
                        {
                            match j {
                                1 => {
                                    {
                                        let __a424_0 = self.epdf_orig_x(i);
                                        self.print_scaled(__a424_0)
                                    };
                                }
                                2 => {
                                    {
                                        let __a425_0 = self.epdf_orig_y(i);
                                        self.print_scaled(__a425_0)
                                    };
                                }
                                3 => {
                                    {
                                        let __a426_0 =
                                            (self.epdf_orig_x(i)).wrapping_add(self.image_width(i));
                                        self.print_scaled(__a426_0)
                                    };
                                }
                                4 => {
                                    {
                                        let __a427_0 = (self.epdf_orig_y(i))
                                            .wrapping_add(self.image_height(i));
                                        self.print_scaled(__a427_0)
                                    };
                                }
                                _ => {}
                            }
                        }
                    } else {
                        self.print_scaled(0i32);
                    }
                    self.print(312i32);
                }
                job_name_code => {
                    self.print(self.job_name);
                }
                _ => {}
            }
            // §497
            self.selector = old_setting;
            {
                let __v428 = self.str_toks(b);
                __av_mem[crate::ix::U((garbage) as usize)].set_hh_rh(__v428);
            }
            self.begin_token_list(
                __av_mem[crate::ix::U((temp_head) as usize)].hh_rh(),
                inserted,
            );
        }
    }

    /// Now we can't postpone the difficulties any longer; we must bravely tackle
    /// `scan_toks`. This function returns a pointer to the tail of a new token
    /// list, and it also makes `def_ref` point to the reference count at the
    /// head of that list.
    /// There are two boolean parameters, `macro_def` and `xpand`. If `macro_def`
    /// is true, the goal is to create the token list for a macro definition;
    /// otherwise the goal is to create the token list for some other \TeX\
    /// primitive: \.{\\mark}, \.{\\output}, \.{\\everypar}, \.{\\lowercase},
    /// \.{\\uppercase}, \.{\\message}, \.{\\errmessage}, \.{\\write}, or
    /// \.{\\special}. In the latter cases a left brace must be scanned next; this
    /// left brace will not be part of the token list, nor will the matching right
    /// brace that comes at the end. If `xpand` is false, the token list will
    /// simply be copied from the input using `get_token`. Otherwise all expandable
    /// tokens will be expanded until unexpandable tokens are left, except that
    /// ...
    // §500
    pub fn scan_toks(&mut self, mut macro_def: bool, mut xpand: bool) -> halfword {
        let mut scan_toks: halfword = 0;
        let mut t: halfword = 0; // §500
        let mut s: halfword = 0; // §500
        let mut p: halfword = 0; // §500
        let mut q: halfword = 0; // §500
        let mut unbalance: halfword = 0; // §500
        let mut hash_brace: halfword = 0; // §500
        let mut tt: halfword = 0; // §500
        let mut c: i32 = 0; // §500
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_found_f: {
            if macro_def {
                self.scanner_status = defining;
            } else {
                self.scanner_status = absorbing;
            }
            self.warning_index = self.cur_cs;
            self.def_ref = self.get_avail();
            {
                let __ix429 = self.def_ref;
                __av_mem[crate::ix::U((__ix429) as usize)].set_hh_lh(null);
            }
            p = self.def_ref;
            hash_brace = 0i32;
            t = zero_token;
            if macro_def {
                // §501
                {
                    'l_done_f: {
                        'l_done1_f: {
                            while true {
                                {
                                    'l_continue_b: loop {
                                        self.intr_weak = true;
                                        self.get_token();
                                        self.intr_weak = false;
                                        if (self.cur_tok < right_brace_limit) {
                                            break 'l_done1_f;
                                        }
                                        if (self.cur_cmd == mac_param) {
                                            // §503
                                            {
                                                s = (match_token).wrapping_add(self.cur_chr);
                                                self.get_token();
                                                if (self.cur_tok < left_brace_limit) {
                                                    {
                                                        hash_brace = self.cur_tok;
                                                        {
                                                            self.dl_list_token_begin();
                                                            q = self.get_avail();
                                                            self.dl_token_end();
                                                            __av_mem[crate::ix::U((p) as usize)]
                                                                .set_hh_rh(q);
                                                            {
                                                                let __v430 = self.cur_tok;
                                                                __av_mem
                                                                    [crate::ix::U((q) as usize)]
                                                                .set_hh_lh(__v430);
                                                            }
                                                            p = q;
                                                        }
                                                        {
                                                            self.dl_list_token_begin();
                                                            q = self.get_avail();
                                                            self.dl_token_end();
                                                            __av_mem[crate::ix::U((p) as usize)]
                                                                .set_hh_rh(q);
                                                            __av_mem[crate::ix::U((q) as usize)]
                                                                .set_hh_lh(end_match_token);
                                                            p = q;
                                                        }
                                                        break 'l_done_f;
                                                    }
                                                }
                                                if (t == 3129i32) {
                                                    {
                                                        {
                                                            self.dg_mark();
                                                            if (self.interaction == error_stop_mode)
                                                            {
                                                            }
                                                            if self.file_line_error_style_p {
                                                                self.print_file_line();
                                                            } else {
                                                                self.print_nl(264i32);
                                                            }
                                                            self.print(909i32);
                                                        }
                                                        {
                                                            self.help_ptr = 2i32;
                                                            self.help_line
                                                                [crate::ix::U((1i32) as usize)] =
                                                                910i32;
                                                            self.help_line
                                                                [crate::ix::U((0i32) as usize)] =
                                                                911i32;
                                                        }
                                                        self.error();
                                                        continue 'l_continue_b;
                                                    }
                                                } else {
                                                    {
                                                        t = (t).wrapping_add(1i32);
                                                        if (self.cur_tok != t) {
                                                            {
                                                                {
                                                                    self.dg_mark();
                                                                    if (self.interaction
                                                                        == error_stop_mode)
                                                                    {
                                                                    }
                                                                    if self.file_line_error_style_p
                                                                    {
                                                                        self.print_file_line();
                                                                    } else {
                                                                        self.print_nl(264i32);
                                                                    }
                                                                    self.print(912i32);
                                                                }
                                                                {
                                                                    self.help_ptr = 2i32;
                                                                    self.help_line[crate::ix::U(
                                                                        (1i32) as usize,
                                                                    )] = 913i32;
                                                                    self.help_line[crate::ix::U(
                                                                        (0i32) as usize,
                                                                    )] = 914i32;
                                                                }
                                                                self.back_error();
                                                            }
                                                        }
                                                        self.cur_tok = s;
                                                    }
                                                }
                                            }
                                        }
                                        // §501
                                        {
                                            self.dl_list_token_begin();
                                            q = self.get_avail();
                                            self.dl_token_end();
                                            __av_mem[crate::ix::U((p) as usize)].set_hh_rh(q);
                                            {
                                                let __v431 = self.cur_tok;
                                                __av_mem[crate::ix::U((q) as usize)]
                                                    .set_hh_lh(__v431);
                                            }
                                            p = q;
                                        }
                                        break 'l_continue_b;
                                    }
                                }
                            }
                        }
                        {
                            self.dl_list_token_begin();
                            q = self.get_avail();
                            self.dl_token_end();
                            __av_mem[crate::ix::U((p) as usize)].set_hh_rh(q);
                            __av_mem[crate::ix::U((q) as usize)].set_hh_lh(end_match_token);
                            p = q;
                        }
                        if (self.cur_cmd == right_brace) {
                            // §502
                            {
                                {
                                    self.dg_mark();
                                    if (self.interaction == error_stop_mode) {}
                                    if self.file_line_error_style_p {
                                        self.print_file_line();
                                    } else {
                                        self.print_nl(264i32);
                                    }
                                    self.print(755i32);
                                }
                                self.align_state = (self.align_state).wrapping_add(1i32);
                                {
                                    self.help_ptr = 2i32;
                                    self.help_line[crate::ix::U((1i32) as usize)] = 907i32;
                                    self.help_line[crate::ix::U((0i32) as usize)] = 908i32;
                                }
                                self.error();
                                break 'l_found_f;
                            }
                        }
                    }
                    // §501
                }
            } else {
                // §500
                self.scan_left_brace();
            }
            // §504
            unbalance = 1i32;
            while true {
                {
                    if xpand {
                        // §505
                        {
                            'l_done2_f: {
                                while true {
                                    {
                                        self.get_next();
                                        if (self.cur_cmd >= call) {
                                            if (__av_mem[crate::ix::U(
                                                (__av_mem[crate::ix::U((self.cur_chr) as usize)]
                                                    .hh_rh())
                                                    as usize,
                                            )]
                                            .hh_lh()
                                                == protected_token)
                                            {
                                                {
                                                    self.cur_cmd = relax;
                                                    self.cur_chr = no_expand_flag;
                                                }
                                            }
                                        }
                                        if (self.cur_cmd <= max_command) {
                                            break 'l_done2_f;
                                        }
                                        if (self.cur_cmd != the) {
                                            {
                                                self.rs_def_expand(macro_def, p);
                                                self.expand();
                                            }
                                        } else {
                                            {
                                                self.ls_the_begin(macro_def);
                                                self.rs_tail(p);
                                                q = self.the_toks();
                                                if (__av_mem[crate::ix::U((temp_head) as usize)]
                                                    .hh_rh()
                                                    != null)
                                                {
                                                    {
                                                        {
                                                            let __v432 = __av_mem[crate::ix::U(
                                                                (temp_head) as usize,
                                                            )]
                                                            .hh_rh();
                                                            __av_mem[crate::ix::U((p) as usize)]
                                                                .set_hh_rh(__v432);
                                                        }
                                                        p = q;
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            self.x_token();
                        }
                    } else {
                        // §504
                        {
                            'l_found1_f: {
                                'l_done3_f: {
                                    if (!self.intr_rec_on) {
                                        if (!self.write_noexpanding) {
                                            if self.bm_rec_on {
                                                // §1963
                                                while true {
                                                    {
                                                        if (self.cur_input.state_field
                                                            != token_list)
                                                        {
                                                            break 'l_done3_f;
                                                        }
                                                        if (self.cur_input.loc_field == null) {
                                                            break 'l_done3_f;
                                                        }
                                                        tt = __av_mem[crate::ix::U(
                                                            (self.cur_input.loc_field) as usize,
                                                        )]
                                                        .hh_lh();
                                                        if (!self.flashtex_bm_quiet(tt)) {
                                                            break 'l_done3_f;
                                                        }
                                                        if (tt >= cs_token_flag) {
                                                            {
                                                                c = __av_eqtb[crate::ix::U(
                                                                    (((tt).wrapping_sub(4095i32))
                                                                        - 1)
                                                                        as usize,
                                                                )]
                                                                .hh_b0();
                                                                if (c >= outer_call) {
                                                                    break 'l_done3_f;
                                                                }
                                                                if (((c <= car_ret)
                                                                    && (c >= tab_mark))
                                                                    && (self.align_state == 0i32))
                                                                {
                                                                    break 'l_done3_f;
                                                                }
                                                                if (c == mac_param) {
                                                                    {
                                                                        self.cur_cs = (tt)
                                                                            .wrapping_sub(4095i32);
                                                                        self.cur_input.loc_field =
                                                                            __av_mem[crate::ix::U(
                                                                                (self
                                                                                    .cur_input
                                                                                    .loc_field)
                                                                                    as usize,
                                                                            )]
                                                                            .hh_rh();
                                                                        self.cur_cmd = c;
                                                                        self.cur_chr = __av_eqtb
                                                                            [crate::ix::U(
                                                                                ((self.cur_cs) - 1)
                                                                                    as usize,
                                                                            )]
                                                                        .hh_rh();
                                                                        if self.rs_on {
                                                                            if (!(*self
                                                                                .rs_seen
                                                                                .at::<630193>(
                                                                                crate::ix::U(
                                                                                    (self.cur_cs)
                                                                                        as usize,
                                                                                ),
                                                                            ))) {
                                                                                self.flashtex_cs_read(self.cur_cs);
                                                                            }
                                                                        }
                                                                        self.cur_tok = tt;
                                                                        break 'l_found1_f;
                                                                    }
                                                                }
                                                                self.cur_input.loc_field = __av_mem
                                                                    [crate::ix::U(
                                                                        (self.cur_input.loc_field)
                                                                            as usize,
                                                                    )]
                                                                .hh_rh();
                                                                if self.rs_on {
                                                                    if (!(*self
                                                                        .rs_seen
                                                                        .at::<630193>(
                                                                            crate::ix::U(
                                                                                ((tt).wrapping_sub(
                                                                                    4095i32,
                                                                                ))
                                                                                    as usize,
                                                                            ),
                                                                        )))
                                                                    {
                                                                        self.flashtex_cs_read(
                                                                            (tt).wrapping_sub(
                                                                                4095i32,
                                                                            ),
                                                                        );
                                                                    }
                                                                }
                                                            }
                                                        } else {
                                                            {
                                                                c = (tt / 256i32);
                                                                if (c == out_param) {
                                                                    break 'l_done3_f;
                                                                }
                                                                if ((c == tab_mark)
                                                                    && (self.align_state == 0i32))
                                                                {
                                                                    break 'l_done3_f;
                                                                }
                                                                if ((tt < right_brace_limit)
                                                                    || (c == mac_param))
                                                                {
                                                                    {
                                                                        self.cur_cs = 0i32;
                                                                        self.cur_input.loc_field =
                                                                            __av_mem[crate::ix::U(
                                                                                (self
                                                                                    .cur_input
                                                                                    .loc_field)
                                                                                    as usize,
                                                                            )]
                                                                            .hh_rh();
                                                                        self.cur_cmd = c;
                                                                        self.cur_chr =
                                                                            (tt % 256i32);
                                                                        if (c == left_brace) {
                                                                            self.align_state =
                                                                                (self.align_state)
                                                                                    .wrapping_add(
                                                                                        1i32,
                                                                                    );
                                                                        } else {
                                                                            if (c == right_brace) {
                                                                                self.align_state = (self.align_state).wrapping_sub(1i32);
                                                                            }
                                                                        }
                                                                        self.cur_tok = tt;
                                                                        break 'l_found1_f;
                                                                    }
                                                                }
                                                                self.cur_input.loc_field = __av_mem
                                                                    [crate::ix::U(
                                                                        (self.cur_input.loc_field)
                                                                            as usize,
                                                                    )]
                                                                .hh_rh();
                                                            }
                                                        }
                                                        {
                                                            self.dl_list_token_begin();
                                                            {
                                                                q = self.avail;
                                                                if (q == null) {
                                                                    q = self.get_avail();
                                                                } else {
                                                                    {
                                                                        self.avail = __av_mem
                                                                            [crate::ix::U(
                                                                                (q) as usize,
                                                                            )]
                                                                        .hh_rh();
                                                                        __av_mem[crate::ix::U(
                                                                            (q) as usize,
                                                                        )]
                                                                        .set_hh_rh(null);
                                                                        self.dl_new_node(q);
                                                                    }
                                                                }
                                                            }
                                                            self.dl_token_end();
                                                            __av_mem[crate::ix::U((p) as usize)]
                                                                .set_hh_rh(q);
                                                            __av_mem[crate::ix::U((q) as usize)]
                                                                .set_hh_lh(tt);
                                                            p = q;
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    // §504
                                    if (!self.intr_rec_on) {
                                        if (!self.write_noexpanding) {
                                            while true {
                                                {
                                                    if (self.cur_input.state_field != token_list) {
                                                        break 'l_done3_f;
                                                    }
                                                    if (self.cur_input.loc_field == null) {
                                                        break 'l_done3_f;
                                                    }
                                                    tt = __av_mem[crate::ix::U(
                                                        (self.cur_input.loc_field) as usize,
                                                    )]
                                                    .hh_lh();
                                                    if (tt >= cs_token_flag) {
                                                        {
                                                            c = __av_eqtb[crate::ix::U(
                                                                (((tt).wrapping_sub(4095i32)) - 1)
                                                                    as usize,
                                                            )]
                                                            .hh_b0();
                                                            if (c >= outer_call) {
                                                                break 'l_done3_f;
                                                            }
                                                            if (((c <= car_ret) && (c >= tab_mark))
                                                                && (self.align_state == 0i32))
                                                            {
                                                                break 'l_done3_f;
                                                            }
                                                            if (c == mac_param) {
                                                                {
                                                                    self.cur_cs =
                                                                        (tt).wrapping_sub(4095i32);
                                                                    self.cur_input.loc_field =
                                                                        __av_mem[crate::ix::U(
                                                                            (self
                                                                                .cur_input
                                                                                .loc_field)
                                                                                as usize,
                                                                        )]
                                                                        .hh_rh();
                                                                    self.cur_cmd = c;
                                                                    self.cur_chr = __av_eqtb
                                                                        [crate::ix::U(
                                                                            ((self.cur_cs) - 1)
                                                                                as usize,
                                                                        )]
                                                                    .hh_rh();
                                                                    if self.rs_on {
                                                                        if (!(*self
                                                                            .rs_seen
                                                                            .at::<630193>(
                                                                                crate::ix::U(
                                                                                    (self.cur_cs)
                                                                                        as usize,
                                                                                ),
                                                                            )))
                                                                        {
                                                                            self.flashtex_cs_read(
                                                                                self.cur_cs,
                                                                            );
                                                                        }
                                                                    }
                                                                    self.cur_tok = tt;
                                                                    break 'l_found1_f;
                                                                }
                                                            }
                                                            self.cur_input.loc_field = __av_mem
                                                                [crate::ix::U(
                                                                    (self.cur_input.loc_field)
                                                                        as usize,
                                                                )]
                                                            .hh_rh();
                                                            if self.rs_on {
                                                                if (!(*self.rs_seen.at::<630193>(
                                                                    crate::ix::U(
                                                                        ((tt).wrapping_sub(4095i32))
                                                                            as usize,
                                                                    ),
                                                                ))) {
                                                                    self.flashtex_cs_read(
                                                                        (tt).wrapping_sub(4095i32),
                                                                    );
                                                                }
                                                            }
                                                        }
                                                    } else {
                                                        {
                                                            c = (tt / 256i32);
                                                            if (c == out_param) {
                                                                break 'l_done3_f;
                                                            }
                                                            if ((c == tab_mark)
                                                                && (self.align_state == 0i32))
                                                            {
                                                                break 'l_done3_f;
                                                            }
                                                            if ((tt < right_brace_limit)
                                                                || (c == mac_param))
                                                            {
                                                                {
                                                                    self.cur_cs = 0i32;
                                                                    self.cur_input.loc_field =
                                                                        __av_mem[crate::ix::U(
                                                                            (self
                                                                                .cur_input
                                                                                .loc_field)
                                                                                as usize,
                                                                        )]
                                                                        .hh_rh();
                                                                    self.cur_cmd = c;
                                                                    self.cur_chr = (tt % 256i32);
                                                                    if (c == left_brace) {
                                                                        self.align_state = (self
                                                                            .align_state)
                                                                            .wrapping_add(1i32);
                                                                    } else {
                                                                        if (c == right_brace) {
                                                                            self.align_state =
                                                                                (self.align_state)
                                                                                    .wrapping_sub(
                                                                                        1i32,
                                                                                    );
                                                                        }
                                                                    }
                                                                    self.cur_tok = tt;
                                                                    break 'l_found1_f;
                                                                }
                                                            }
                                                            self.cur_input.loc_field = __av_mem
                                                                [crate::ix::U(
                                                                    (self.cur_input.loc_field)
                                                                        as usize,
                                                                )]
                                                            .hh_rh();
                                                        }
                                                    }
                                                    {
                                                        self.dl_list_token_begin();
                                                        {
                                                            q = self.avail;
                                                            if (q == null) {
                                                                q = self.get_avail();
                                                            } else {
                                                                {
                                                                    self.avail = __av_mem
                                                                        [crate::ix::U(
                                                                            (q) as usize,
                                                                        )]
                                                                    .hh_rh();
                                                                    __av_mem[crate::ix::U(
                                                                        (q) as usize,
                                                                    )]
                                                                    .set_hh_rh(null);
                                                                    self.dl_new_node(q);
                                                                }
                                                            }
                                                        }
                                                        self.dl_token_end();
                                                        __av_mem[crate::ix::U((p) as usize)]
                                                            .set_hh_rh(q);
                                                        __av_mem[crate::ix::U((q) as usize)]
                                                            .set_hh_lh(tt);
                                                        p = q;
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                                self.intr_weak = true;
                                self.get_token();
                                self.intr_weak = false;
                            }
                        }
                    }
                    if (self.cur_tok < right_brace_limit) {
                        if (self.cur_cmd < right_brace) {
                            unbalance = (unbalance).wrapping_add(1i32);
                        } else {
                            {
                                unbalance = (unbalance).wrapping_sub(1i32);
                                if (unbalance == 0i32) {
                                    break 'l_found_f;
                                }
                            }
                        }
                    } else {
                        if (self.cur_cmd == mac_param) {
                            if macro_def {
                                // §506
                                {
                                    s = self.cur_tok;
                                    if xpand {
                                        self.get_x_token();
                                    } else {
                                        self.get_token();
                                    }
                                    if (self.cur_cmd != mac_param) {
                                        if ((self.cur_tok <= zero_token) || (self.cur_tok > t)) {
                                            {
                                                {
                                                    self.dg_mark();
                                                    if (self.interaction == error_stop_mode) {}
                                                    if self.file_line_error_style_p {
                                                        self.print_file_line();
                                                    } else {
                                                        self.print_nl(264i32);
                                                    }
                                                    self.print(915i32);
                                                }
                                                self.sprint_cs(self.warning_index);
                                                {
                                                    self.help_ptr = 3i32;
                                                    self.help_line[crate::ix::U((2i32) as usize)] =
                                                        916i32;
                                                    self.help_line[crate::ix::U((1i32) as usize)] =
                                                        917i32;
                                                    self.help_line[crate::ix::U((0i32) as usize)] =
                                                        918i32;
                                                }
                                                self.back_error();
                                                self.cur_tok = s;
                                            }
                                        } else {
                                            self.cur_tok = (1232i32).wrapping_add(self.cur_chr);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    // §504
                    {
                        self.dl_list_token_begin();
                        q = self.get_avail();
                        self.dl_token_end();
                        __av_mem[crate::ix::U((p) as usize)].set_hh_rh(q);
                        {
                            let __v433 = self.cur_tok;
                            __av_mem[crate::ix::U((q) as usize)].set_hh_lh(__v433);
                        }
                        p = q;
                    }
                }
            }
        }
        // §500
        self.scanner_status = normal;
        self.ls_toks_done(macro_def);
        if (hash_brace != 0i32) {
            {
                self.dl_list_token_begin();
                q = self.get_avail();
                self.dl_token_end();
                __av_mem[crate::ix::U((p) as usize)].set_hh_rh(q);
                __av_mem[crate::ix::U((q) as usize)].set_hh_lh(hash_brace);
                p = q;
            }
        }
        scan_toks = p;
        scan_toks
    }

    /// The `read_toks` procedure constructs a token list like that for any
    /// macro definition, and makes `cur_val` point to it. Parameter `r` points
    /// to the control sequence that will receive this token list.
    // §509
    pub fn read_toks(&mut self, mut n: i32, mut r: halfword, mut j: halfword) {
        let mut p: halfword = 0; // §509
        let mut q: halfword = 0; // §509
        let mut s: i32 = 0; // §509
        let mut m: small_number = 0; // §509
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        self.scanner_status = defining;
        self.warning_index = r;
        self.def_ref = self.get_avail();
        {
            let __ix434 = self.def_ref;
            __av_mem[crate::ix::U((__ix434) as usize)].set_hh_lh(null);
        }
        p = self.def_ref;
        {
            self.dl_list_token_begin();
            q = self.get_avail();
            self.dl_token_end();
            __av_mem[crate::ix::U((p) as usize)].set_hh_rh(q);
            __av_mem[crate::ix::U((q) as usize)].set_hh_lh(end_match_token);
            p = q;
        }
        if ((n < 0i32) || (n > 15i32)) {
            m = 16i32;
        } else {
            m = n;
        }
        s = self.align_state;
        self.align_state = 1000000i32;
        loop {
            'l_done_f: {
                // §510
                self.begin_file_reading();
                self.cur_input.name_field = (m).wrapping_add(1i32);
                if ((*self.read_open.at::<17>(crate::ix::U((m) as usize))) == closed) {
                    // §511
                    if (self.interaction > nonstop_mode) {
                        if (n < 0i32) {
                            {
                                self.print(345i32);
                                self.term_input();
                            }
                        } else {
                            {
                                self.print_ln();
                                self.sprint_cs(r);
                                {
                                    self.print(61i32);
                                    self.term_input();
                                }
                                n = (1i32).wrapping_neg();
                            }
                        }
                    } else {
                        {
                            self.cur_input.limit_field = 0i32;
                            self.fatal_error(919i32);
                        }
                    }
                } else {
                    // §510
                    if ((*self.read_open.at::<17>(crate::ix::U((m) as usize))) == just_open) {
                        // §512
                        if {
                            let mut __f0 =
                                ::core::mem::take(&mut self.read_file[crate::ix::U((m) as usize)]);
                            let __r = self.input_ln(&mut __f0, false);
                            self.read_file[crate::ix::U((m) as usize)] = __f0;
                            __r
                        } {
                            self.read_open[crate::ix::U((m) as usize)] = normal;
                        } else {
                            {
                                {
                                    let mut __f0 = ::core::mem::take(
                                        &mut self.read_file[crate::ix::U((m) as usize)],
                                    );
                                    let __r = self.a_close(&mut __f0);
                                    self.read_file[crate::ix::U((m) as usize)] = __f0;
                                    __r
                                };
                                self.read_open[crate::ix::U((m) as usize)] = closed;
                            }
                        }
                    } else {
                        // §513
                        {
                            if (!{
                                let mut __f0 = ::core::mem::take(
                                    &mut self.read_file[crate::ix::U((m) as usize)],
                                );
                                let __r = self.input_ln(&mut __f0, true);
                                self.read_file[crate::ix::U((m) as usize)] = __f0;
                                __r
                            }) {
                                {
                                    {
                                        let mut __f0 = ::core::mem::take(
                                            &mut self.read_file[crate::ix::U((m) as usize)],
                                        );
                                        let __r = self.a_close(&mut __f0);
                                        self.read_file[crate::ix::U((m) as usize)] = __f0;
                                        __r
                                    };
                                    self.read_open[crate::ix::U((m) as usize)] = closed;
                                    if (self.align_state != 1000000i32) {
                                        {
                                            self.runaway();
                                            {
                                                self.dg_mark();
                                                if (self.interaction == error_stop_mode) {}
                                                if self.file_line_error_style_p {
                                                    self.print_file_line();
                                                } else {
                                                    self.print_nl(264i32);
                                                }
                                                self.print(920i32);
                                            }
                                            self.print_esc(623i32);
                                            {
                                                self.help_ptr = 1i32;
                                                self.help_line[crate::ix::U((0i32) as usize)] =
                                                    921i32;
                                            }
                                            self.align_state = 1000000i32;
                                            self.cur_input.limit_field = 0i32;
                                            self.error();
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                // §510
                self.cur_input.limit_field = self.last;
                if ((__av_eqtb[crate::ix::U(((29325i32) - 1) as usize)].int() < 0i32)
                    || (__av_eqtb[crate::ix::U(((29325i32) - 1) as usize)].int() > 255i32))
                {
                    self.cur_input.limit_field = (self.cur_input.limit_field).wrapping_sub(1i32);
                } else {
                    {
                        let __ix435 = self.cur_input.limit_field;
                        let __v436 = __av_eqtb[crate::ix::U(((29325i32) - 1) as usize)].int();
                        self.buffer[crate::ix::U((__ix435) as usize)] = __v436;
                    }
                }
                self.first = (self.cur_input.limit_field).wrapping_add(1i32);
                self.cur_input.loc_field = self.cur_input.start_field;
                self.cur_input.state_field = new_line;
                // §1762
                if (j == 1i32) {
                    {
                        while (self.cur_input.loc_field <= self.cur_input.limit_field) {
                            {
                                self.cur_chr = (*self.buffer.at::<200001>(crate::ix::U(
                                    (self.cur_input.loc_field) as usize,
                                )));
                                self.cur_input.loc_field =
                                    (self.cur_input.loc_field).wrapping_add(1i32);
                                if (self.cur_chr == 32i32) {
                                    self.cur_tok = space_token;
                                } else {
                                    self.cur_tok = (self.cur_chr).wrapping_add(3072i32);
                                }
                                {
                                    self.dl_list_token_begin();
                                    q = self.get_avail();
                                    self.dl_token_end();
                                    __av_mem[crate::ix::U((p) as usize)].set_hh_rh(q);
                                    {
                                        let __v437 = self.cur_tok;
                                        __av_mem[crate::ix::U((q) as usize)].set_hh_lh(__v437);
                                    }
                                    p = q;
                                }
                            }
                        }
                        break 'l_done_f;
                    }
                }
                // §510
                while true {
                    {
                        self.get_token();
                        if (self.cur_tok == 0i32) {
                            break 'l_done_f;
                        }
                        if (self.align_state < 1000000i32) {
                            {
                                loop {
                                    self.get_token();
                                    if (self.cur_tok == 0i32) {
                                        break;
                                    }
                                }
                                self.align_state = 1000000i32;
                                break 'l_done_f;
                            }
                        }
                        {
                            self.dl_list_token_begin();
                            q = self.get_avail();
                            self.dl_token_end();
                            __av_mem[crate::ix::U((p) as usize)].set_hh_rh(q);
                            {
                                let __v438 = self.cur_tok;
                                __av_mem[crate::ix::U((q) as usize)].set_hh_lh(__v438);
                            }
                            p = q;
                        }
                    }
                }
            }
            self.end_file_reading();
            if (self.align_state == 1000000i32) {
                break;
            }
        }
        // §509
        self.cur_val = self.def_ref;
        self.scanner_status = normal;
        self.align_state = s;
    }

    /// Here is a procedure that ignores text until coming to an \.{\\or},
    /// \.{\\else}, or \.{\\fi} at the current level of $\.{\\if}\ldots\.{\\fi}$
    /// nesting. After it has acted, `cur_chr` will indicate the token that
    /// was found, but `cur_tok` will not be set (because this makes the
    /// procedure run faster).
    // §521
    pub fn pass_text(&mut self) {
        let mut l: i32 = 0; // §521
        let mut save_scanner_status: small_number = 0; // §521
        let mut t: halfword = 0; // §521
        let mut q: halfword = 0; // §521
        let mut c: i32 = 0; // §521
        let mut wn: bool = false; // §521
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_done_f: {
            save_scanner_status = self.scanner_status;
            self.scanner_status = skipping;
            l = 0i32;
            self.skip_line = self.line;
            wn = self.write_noexpanding;
            while true {
                {
                    'l_continue_b: loop {
                        if (self.cur_input.state_field == token_list) {
                            if (self.cur_input.loc_field != null) {
                                if (!(self.intr_rec_on || self.bm_rec_on)) {
                                    if (!wn) {
                                        {
                                            t = __av_mem
                                                [crate::ix::U((self.cur_input.loc_field) as usize)]
                                            .hh_lh();
                                            if (t >= cs_token_flag) {
                                                {
                                                    q = (t).wrapping_sub(4095i32);
                                                    c = __av_eqtb[crate::ix::U(((q) - 1) as usize)]
                                                        .hh_b0();
                                                    if ((c < outer_call)
                                                        && (((c > car_ret) || (c < tab_mark))
                                                            || (self.align_state != 0i32)))
                                                    {
                                                        {
                                                            if ((c != fi_or_else) && (c != if_test))
                                                            {
                                                                {
                                                                    self.cur_input.loc_field =
                                                                        __av_mem[crate::ix::U(
                                                                            (self
                                                                                .cur_input
                                                                                .loc_field)
                                                                                as usize,
                                                                        )]
                                                                        .hh_rh();
                                                                    if self.rs_on {
                                                                        if (!(*self
                                                                            .rs_seen
                                                                            .at::<630193>(
                                                                                crate::ix::U(
                                                                                    (q) as usize,
                                                                                ),
                                                                            )))
                                                                        {
                                                                            self.flashtex_cs_read(
                                                                                q,
                                                                            );
                                                                        }
                                                                    }
                                                                    continue 'l_continue_b;
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            } else {
                                                {
                                                    c = (t / 256i32);
                                                    if ((c != out_param)
                                                        && ((c != tab_mark)
                                                            || (self.align_state != 0i32)))
                                                    {
                                                        {
                                                            self.cur_input.loc_field = __av_mem
                                                                [crate::ix::U(
                                                                    (self.cur_input.loc_field)
                                                                        as usize,
                                                                )]
                                                            .hh_rh();
                                                            if (c == left_brace) {
                                                                self.align_state = (self
                                                                    .align_state)
                                                                    .wrapping_add(1i32);
                                                            } else {
                                                                if (c == right_brace) {
                                                                    self.align_state = (self
                                                                        .align_state)
                                                                        .wrapping_sub(1i32);
                                                                }
                                                            }
                                                            continue 'l_continue_b;
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        self.get_next();
                        if (self.cur_cmd == fi_or_else) {
                            {
                                if (l == 0i32) {
                                    break 'l_done_f;
                                }
                                if (self.cur_chr == fi_code) {
                                    l = (l).wrapping_sub(1i32);
                                }
                            }
                        } else {
                            if (self.cur_cmd == if_test) {
                                l = (l).wrapping_add(1i32);
                            }
                        }
                        break 'l_continue_b;
                    }
                }
            }
        }
        self.scanner_status = save_scanner_status;
        if (__av_eqtb[crate::ix::U(((29381i32) - 1) as usize)].int() > 0i32) {
            self.show_cur_cmd_chr();
        }
    }

    /// Here's a procedure that changes the `if_limit` code corresponding to
    /// a given value of `cond_ptr`.
    // §524
    pub fn change_if_limit(&mut self, mut l: small_number, mut p: halfword) {
        let mut q: halfword = 0; // §524
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            if (p == self.cond_ptr) {
                self.if_limit = l;
            } else {
                {
                    q = self.cond_ptr;
                    while true {
                        {
                            if (q == null) {
                                self.confusion(922i32);
                            }
                            if (__av_mem[crate::ix::U((q) as usize)].hh_rh() == p) {
                                {
                                    __av_mem[crate::ix::U((q) as usize)].set_hh_b0(l);
                                    break 'l_exit_f;
                                }
                            }
                            q = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                        }
                    }
                }
            }
        }
    }

    /// A condition is started when the `expand` procedure encounters
    /// an `if_test` command; in that case `expand` reduces to `conditional`,
    /// which is a recursive procedure.
    // §525
    pub fn conditional(&mut self) {
        let mut b: bool = false; // §525
        let mut e: bool = false; // §525
        let mut r: i32 = 0; // §525
        let mut m: i32 = 0; // §525
        let mut n: i32 = 0; // §525
        let mut p: halfword = 0; // §525
        let mut q: halfword = 0; // §525
        let mut save_scanner_status: small_number = 0; // §525
        let mut save_cond_ptr: halfword = 0; // §525
        let mut this_if: small_number = 0; // §525
        let mut is_unless: bool = false; // §525
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            'l_common_ending_f: {
                if (__av_eqtb[crate::ix::U(((29381i32) - 1) as usize)].int() > 0i32) {
                    if (__av_eqtb[crate::ix::U(((29313i32) - 1) as usize)].int() <= 1i32) {
                        self.show_cur_cmd_chr();
                    }
                }
                // §522
                {
                    self.dl_token_begin();
                    p = self.get_node(if_node_size);
                    self.dl_token_end();
                    {
                        let __v439 = self.cond_ptr;
                        __av_mem[crate::ix::U((p) as usize)].set_hh_rh(__v439);
                    }
                    {
                        let __v440 = self.if_limit;
                        __av_mem[crate::ix::U((p) as usize)].set_hh_b0(__v440);
                    }
                    {
                        let __v441 = self.cur_if;
                        __av_mem[crate::ix::U((p) as usize)].set_hh_b1(__v441);
                    }
                    {
                        let __v442 = self.if_line;
                        __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_int(__v442);
                    }
                    self.cond_ptr = p;
                    self.cur_if = self.cur_chr;
                    self.if_limit = if_code;
                    self.if_line = self.line;
                    self.ls_cond_depth = (self.ls_cond_depth).wrapping_add(1i32);
                    if (self.ls_cond_depth <= ls_cond_size) {
                        {
                            let __ix443 = self.ls_cond_depth;
                            let __v444 = self.cur_input.synctex_tag_field;
                            self.ls_cond_tag[crate::ix::U((__ix443) as usize)] = __v444;
                        }
                    }
                }
                // §525
                save_cond_ptr = self.cond_ptr;
                is_unless = (self.cur_chr >= unless_code);
                this_if = (self.cur_chr % unless_code);
                // §528
                match this_if {
                    if_char_code | if_cat_code => {
                        // §533
                        {
                            {
                                self.get_x_token();
                                if (self.cur_cmd == relax) {
                                    if (self.cur_chr == no_expand_flag) {
                                        {
                                            self.cur_cmd = active_char;
                                            self.cur_chr = (self.cur_tok).wrapping_sub(4096i32);
                                        }
                                    }
                                }
                            }
                            if ((self.cur_cmd > active_char) || (self.cur_chr > 255i32)) {
                                {
                                    m = relax;
                                    n = 256i32;
                                }
                            } else {
                                {
                                    m = self.cur_cmd;
                                    n = self.cur_chr;
                                }
                            }
                            {
                                self.get_x_token();
                                if (self.cur_cmd == relax) {
                                    if (self.cur_chr == no_expand_flag) {
                                        {
                                            self.cur_cmd = active_char;
                                            self.cur_chr = (self.cur_tok).wrapping_sub(4096i32);
                                        }
                                    }
                                }
                            }
                            if ((self.cur_cmd > active_char) || (self.cur_chr > 255i32)) {
                                {
                                    self.cur_cmd = relax;
                                    self.cur_chr = 256i32;
                                }
                            }
                            if (this_if == if_char_code) {
                                b = (n == self.cur_chr);
                            } else {
                                b = (m == self.cur_cmd);
                            }
                        }
                    }
                    if_int_code | if_dim_code => {
                        // §530
                        {
                            if (this_if == if_int_code) {
                                self.scan_int();
                            } else {
                                self.scan_dimen(false, false, false);
                            }
                            n = self.cur_val;
                            // §433
                            loop {
                                self.get_x_token();
                                if (self.cur_cmd != spacer) {
                                    break;
                                }
                            }
                            // §530
                            if ((self.cur_tok >= 3132i32) && (self.cur_tok <= 3134i32)) {
                                r = (self.cur_tok).wrapping_sub(3072i32);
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
                                        self.print(948i32);
                                    }
                                    self.print_cmd_chr(if_test, this_if);
                                    {
                                        self.help_ptr = 1i32;
                                        self.help_line[crate::ix::U((0i32) as usize)] = 949i32;
                                    }
                                    self.back_error();
                                    r = 61i32;
                                }
                            }
                            if (this_if == if_int_code) {
                                self.scan_int();
                            } else {
                                self.scan_dimen(false, false, false);
                            }
                            match r {
                                60 => {
                                    b = (n < self.cur_val);
                                }
                                61 => {
                                    b = (n == self.cur_val);
                                }
                                62 => {
                                    b = (n > self.cur_val);
                                }
                                _ => {}
                            }
                        }
                    }
                    if_odd_code => {
                        // §531
                        {
                            self.scan_int();
                            b = (((self.cur_val) % 2) != 0);
                        }
                    }
                    if_vmode_code => {
                        // §528
                        b = ((self.cur_list.mode_field).wrapping_abs() == vmode);
                    }
                    if_hmode_code => {
                        b = ((self.cur_list.mode_field).wrapping_abs() == hmode);
                    }
                    if_mmode_code => {
                        b = ((self.cur_list.mode_field).wrapping_abs() == mmode);
                    }
                    if_inner_code => {
                        b = (self.cur_list.mode_field < 0i32);
                    }
                    if_void_code | if_hbox_code | if_vbox_code => {
                        // §532
                        {
                            self.scan_register_num();
                            {
                                if self.bm_rec_on {
                                    self.flashtex_bm_box(self.cur_val);
                                }
                                if (self.cur_val < 256i32) {
                                    p = __av_eqtb[crate::ix::U(
                                        (((box_base).wrapping_add(self.cur_val)) - 1) as usize,
                                    )]
                                    .hh_rh();
                                } else {
                                    {
                                        self.find_sa_element(box_val, self.cur_val, false);
                                        if (self.cur_ptr == null) {
                                            p = null;
                                        } else {
                                            p = __av_mem[crate::ix::U(
                                                ((self.cur_ptr).wrapping_add(1i32)) as usize,
                                            )]
                                            .hh_rh();
                                        }
                                    }
                                }
                            }
                            if self.bm_rec_on {
                                self.flashtex_bm_box_use(self.cur_val, 2i32);
                            }
                            if (this_if == if_void_code) {
                                b = (p == null);
                            } else {
                                if (p == null) {
                                    b = false;
                                } else {
                                    if (this_if == if_hbox_code) {
                                        b = (__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                            == hlist_node);
                                    } else {
                                        b = (__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                            == vlist_node);
                                    }
                                }
                            }
                        }
                    }
                    ifx_code => {
                        // §534
                        {
                            save_scanner_status = self.scanner_status;
                            self.scanner_status = normal;
                            self.get_next();
                            n = self.cur_cs;
                            p = self.cur_cmd;
                            q = self.cur_chr;
                            self.get_next();
                            if (self.cur_cmd != p) {
                                b = false;
                            } else {
                                if (self.cur_cmd < call) {
                                    b = (self.cur_chr == q);
                                } else {
                                    // §535
                                    {
                                        self.ls_use_ifx(self.cur_chr);
                                        self.ls_use_ifx(
                                            __av_eqtb[crate::ix::U(((n) - 1) as usize)].hh_rh(),
                                        );
                                        p = __av_mem[crate::ix::U((self.cur_chr) as usize)].hh_rh();
                                        q = __av_mem[crate::ix::U(
                                            (__av_eqtb[crate::ix::U(((n) - 1) as usize)].hh_rh())
                                                as usize,
                                        )]
                                        .hh_rh();
                                        if (p == q) {
                                            b = true;
                                        } else {
                                            {
                                                while ((p != null) && (q != null)) {
                                                    if (__av_mem[crate::ix::U((p) as usize)]
                                                        .hh_lh()
                                                        != __av_mem[crate::ix::U((q) as usize)]
                                                            .hh_lh())
                                                    {
                                                        p = null;
                                                    } else {
                                                        {
                                                            p = __av_mem
                                                                [crate::ix::U((p) as usize)]
                                                            .hh_rh();
                                                            q = __av_mem
                                                                [crate::ix::U((q) as usize)]
                                                            .hh_rh();
                                                        }
                                                    }
                                                }
                                                b = ((p == null) && (q == null));
                                                self.rs_ifx(
                                                    self.cur_chr,
                                                    __av_eqtb[crate::ix::U(((n) - 1) as usize)]
                                                        .hh_rh(),
                                                    b,
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                            // §534
                            self.scanner_status = save_scanner_status;
                        }
                    }
                    if_eof_code => {
                        // §528
                        {
                            self.scan_four_bit_int_or_18();
                            if (self.cur_val == 18i32) {
                                b = (!self.shellenabledp);
                            } else {
                                b = ((*self
                                    .read_open
                                    .at::<17>(crate::ix::U((self.cur_val) as usize)))
                                    == closed);
                            }
                        }
                    }
                    if_true_code => {
                        b = true;
                    }
                    if_false_code => {
                        b = false;
                    }
                    if_def_code => {
                        // §1767
                        {
                            save_scanner_status = self.scanner_status;
                            self.scanner_status = normal;
                            self.get_next();
                            b = (self.cur_cmd != undefined_cs);
                            self.scanner_status = save_scanner_status;
                        }
                    }
                    if_cs_code => {
                        // §1768
                        {
                            n = self.get_avail();
                            p = n;
                            e = self.is_in_csname;
                            self.is_in_csname = true;
                            loop {
                                self.get_x_token();
                                if (self.cur_cs == 0i32) {
                                    {
                                        self.dl_list_token_begin();
                                        q = self.get_avail();
                                        self.dl_token_end();
                                        __av_mem[crate::ix::U((p) as usize)].set_hh_rh(q);
                                        {
                                            let __v445 = self.cur_tok;
                                            __av_mem[crate::ix::U((q) as usize)].set_hh_lh(__v445);
                                        }
                                        p = q;
                                    }
                                }
                                if (self.cur_cs != 0i32) {
                                    break;
                                }
                            }
                            if (self.cur_cmd != end_cs_name) {
                                // §400
                                {
                                    {
                                        self.dg_mark();
                                        if (self.interaction == error_stop_mode) {}
                                        if self.file_line_error_style_p {
                                            self.print_file_line();
                                        } else {
                                            self.print_nl(264i32);
                                        }
                                        self.print(723i32);
                                    }
                                    self.print_esc(590i32);
                                    self.print(724i32);
                                    {
                                        self.help_ptr = 2i32;
                                        self.help_line[crate::ix::U((1i32) as usize)] = 725i32;
                                        self.help_line[crate::ix::U((0i32) as usize)] = 726i32;
                                    }
                                    self.back_error();
                                }
                            }
                            // §1769
                            m = self.first;
                            p = __av_mem[crate::ix::U((n) as usize)].hh_rh();
                            while (p != null) {
                                {
                                    if (m >= self.pk_buf_stack) {
                                        {
                                            self.pk_buf_stack = (m).wrapping_add(1i32);
                                            if (m >= self.max_buf_stack) {
                                                {
                                                    self.max_buf_stack = (m).wrapping_add(1i32);
                                                    if (self.max_buf_stack == buf_size) {
                                                        self.overflow(258i32, buf_size);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    {
                                        let __v446 =
                                            (__av_mem[crate::ix::U((p) as usize)].hh_lh() % 256i32);
                                        self.buffer[crate::ix::U((m) as usize)] = __v446;
                                    }
                                    m = (m).wrapping_add(1i32);
                                    p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                                }
                            }
                            if (m > (self.first).wrapping_add(1i32)) {
                                self.cur_cs =
                                    self.id_lookup(self.first, (m).wrapping_sub(self.first));
                            } else {
                                if (m == self.first) {
                                    self.cur_cs = null_cs;
                                } else {
                                    self.cur_cs = (single_base).wrapping_add(
                                        (*self
                                            .buffer
                                            .at::<200001>(crate::ix::U((self.first) as usize))),
                                    );
                                }
                            }
                            // §1768
                            self.flush_list(n);
                            if self.rs_on {
                                if (self.cur_cs < hash_base) {
                                    if (!(*self
                                        .rs_seen
                                        .at::<630193>(crate::ix::U((self.cur_cs) as usize))))
                                    {
                                        self.flashtex_cs_read(self.cur_cs);
                                    }
                                }
                            }
                            if self.intr_rec_on {
                                self.flashtex_intr_read(self.cur_cs);
                            }
                            if self.bm_rec_on {
                                self.flashtex_bm_read(self.cur_cs);
                            }
                            b = (__av_eqtb[crate::ix::U(((self.cur_cs) - 1) as usize)].hh_b0()
                                != undefined_cs);
                            self.is_in_csname = e;
                        }
                    }
                    if_in_csname_code => {
                        // §1770
                        b = self.is_in_csname;
                    }
                    if_pdfabs_dim_code | if_pdfabs_num_code => {
                        {
                            if (this_if == if_pdfabs_num_code) {
                                self.scan_int();
                            } else {
                                self.scan_dimen(false, false, false);
                            }
                            n = self.cur_val;
                            if (n < 0i32) {
                                n = (n).wrapping_neg();
                            }
                            // §433
                            loop {
                                self.get_x_token();
                                if (self.cur_cmd != spacer) {
                                    break;
                                }
                            }
                            // §1770
                            if ((self.cur_tok >= 3132i32) && (self.cur_tok <= 3134i32)) {
                                r = (self.cur_tok).wrapping_sub(3072i32);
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
                                        self.print(948i32);
                                    }
                                    self.print_cmd_chr(if_test, this_if);
                                    {
                                        self.help_ptr = 1i32;
                                        self.help_line[crate::ix::U((0i32) as usize)] = 949i32;
                                    }
                                    self.back_error();
                                    r = 61i32;
                                }
                            }
                            if (this_if == if_pdfabs_num_code) {
                                self.scan_int();
                            } else {
                                self.scan_dimen(false, false, false);
                            }
                            if (self.cur_val < 0i32) {
                                self.cur_val = (self.cur_val).wrapping_neg();
                            }
                            match r {
                                60 => {
                                    b = (n < self.cur_val);
                                }
                                61 => {
                                    b = (n == self.cur_val);
                                }
                                62 => {
                                    b = (n > self.cur_val);
                                }
                                _ => {}
                            }
                        }
                    }
                    if_font_char_code => {
                        self.scan_font_ident();
                        n = self.cur_val;
                        self.scan_char_num();
                        if (((*self.font_bc.at::<9001>(crate::ix::U((n) as usize)))
                            <= self.cur_val)
                            && ((*self.font_ec.at::<9001>(crate::ix::U((n) as usize)))
                                >= self.cur_val))
                        {
                            b = ({
                                let __s447 =
                                    ((*self.char_base.at::<9001>(crate::ix::U((n) as usize)))
                                        .wrapping_add(self.effective_char(true, n, self.cur_val)))
                                        as usize;
                                (*self.font_info.at::<8000001>(crate::ix::U(__s447)))
                            }
                            .qqqq_b0()
                                > min_quarterword);
                        } else {
                            b = false;
                        }
                    }
                    if_case_code => {
                        // §536
                        {
                            self.scan_int();
                            n = self.cur_val;
                            if (__av_eqtb[crate::ix::U(((29313i32) - 1) as usize)].int() > 1i32) {
                                {
                                    self.begin_diagnostic();
                                    self.print(950i32);
                                    self.print_int(((n) as i64));
                                    self.print_char(125i32);
                                    self.end_diagnostic(false);
                                }
                            }
                            while (n != 0i32) {
                                {
                                    self.pass_text();
                                    if (self.cond_ptr == save_cond_ptr) {
                                        if (self.cur_chr == or_code) {
                                            n = (n).wrapping_sub(1i32);
                                        } else {
                                            break 'l_common_ending_f;
                                        }
                                    } else {
                                        if (self.cur_chr == fi_code) {
                                            // §523
                                            {
                                                if self.intr_rec_on {
                                                    self.flashtex_intr_pop_cond();
                                                }
                                                if self.bm_rec_on {
                                                    self.flashtex_bm_pop_cond();
                                                }
                                                if ((*self.if_stack.at::<16>(crate::ix::U(
                                                    (self.in_open) as usize,
                                                ))) == self.cond_ptr)
                                                {
                                                    self.if_warning();
                                                }
                                                p = self.cond_ptr;
                                                self.if_line = __av_mem[crate::ix::U(
                                                    ((p).wrapping_add(1i32)) as usize,
                                                )]
                                                .int();
                                                self.cur_if =
                                                    __av_mem[crate::ix::U((p) as usize)].hh_b1();
                                                self.if_limit =
                                                    __av_mem[crate::ix::U((p) as usize)].hh_b0();
                                                self.cond_ptr =
                                                    __av_mem[crate::ix::U((p) as usize)].hh_rh();
                                                self.ls_cond_depth =
                                                    (self.ls_cond_depth).wrapping_sub(1i32);
                                                self.free_node(p, if_node_size);
                                            }
                                        }
                                    }
                                }
                            }
                            // §536
                            self.change_if_limit(or_code, save_cond_ptr);
                            break 'l_exit_f;
                        }
                    }
                    if_pdfprimitive_code => {
                        // §528
                        {
                            save_scanner_status = self.scanner_status;
                            self.scanner_status = normal;
                            self.get_next();
                            self.scanner_status = save_scanner_status;
                            if (self.cur_cs < hash_base) {
                                m = self.prim_lookup((self.cur_cs).wrapping_sub(257i32));
                            } else {
                                m = self.prim_lookup(
                                    (*self.hash.at::<629679>(crate::ix::U(
                                        ((self.cur_cs) - 514) as usize,
                                    )))
                                    .rh(),
                                );
                            }
                            b = ((((self.cur_cmd != undefined_cs) && (m != undefined_primitive))
                                && (self.cur_cmd
                                    == __av_eqtb[crate::ix::U(
                                        (((prim_eqtb_base).wrapping_add(m)) - 1) as usize,
                                    )]
                                    .hh_b0()))
                                && (self.cur_chr
                                    == __av_eqtb[crate::ix::U(
                                        (((prim_eqtb_base).wrapping_add(m)) - 1) as usize,
                                    )]
                                    .hh_rh()));
                        }
                    }
                    _ => {}
                }
                // §525
                if is_unless {
                    b = (!b);
                }
                if (__av_eqtb[crate::ix::U(((29313i32) - 1) as usize)].int() > 1i32) {
                    // §529
                    {
                        self.begin_diagnostic();
                        if b {
                            self.print(946i32);
                        } else {
                            self.print(947i32);
                        }
                        self.end_diagnostic(false);
                    }
                }
                // §525
                if b {
                    {
                        self.change_if_limit(else_code, save_cond_ptr);
                        break 'l_exit_f;
                    }
                }
                // §527
                while true {
                    {
                        self.pass_text();
                        if (self.cond_ptr == save_cond_ptr) {
                            {
                                if (self.cur_chr != or_code) {
                                    break 'l_common_ending_f;
                                }
                                {
                                    self.dg_mark();
                                    if (self.interaction == error_stop_mode) {}
                                    if self.file_line_error_style_p {
                                        self.print_file_line();
                                    } else {
                                        self.print_nl(264i32);
                                    }
                                    self.print(944i32);
                                }
                                self.print_esc(942i32);
                                {
                                    self.help_ptr = 1i32;
                                    self.help_line[crate::ix::U((0i32) as usize)] = 945i32;
                                }
                                self.error();
                            }
                        } else {
                            if (self.cur_chr == fi_code) {
                                // §523
                                {
                                    if self.intr_rec_on {
                                        self.flashtex_intr_pop_cond();
                                    }
                                    if self.bm_rec_on {
                                        self.flashtex_bm_pop_cond();
                                    }
                                    if ((*self
                                        .if_stack
                                        .at::<16>(crate::ix::U((self.in_open) as usize)))
                                        == self.cond_ptr)
                                    {
                                        self.if_warning();
                                    }
                                    p = self.cond_ptr;
                                    self.if_line = __av_mem
                                        [crate::ix::U(((p).wrapping_add(1i32)) as usize)]
                                    .int();
                                    self.cur_if = __av_mem[crate::ix::U((p) as usize)].hh_b1();
                                    self.if_limit = __av_mem[crate::ix::U((p) as usize)].hh_b0();
                                    self.cond_ptr = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                                    self.ls_cond_depth = (self.ls_cond_depth).wrapping_sub(1i32);
                                    self.free_node(p, if_node_size);
                                }
                            }
                        }
                    }
                }
            }
            // §525
            if (self.cur_chr == fi_code) {
                // §523
                {
                    if self.intr_rec_on {
                        self.flashtex_intr_pop_cond();
                    }
                    if self.bm_rec_on {
                        self.flashtex_bm_pop_cond();
                    }
                    if ((*self
                        .if_stack
                        .at::<16>(crate::ix::U((self.in_open) as usize)))
                        == self.cond_ptr)
                    {
                        self.if_warning();
                    }
                    p = self.cond_ptr;
                    self.if_line = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].int();
                    self.cur_if = __av_mem[crate::ix::U((p) as usize)].hh_b1();
                    self.if_limit = __av_mem[crate::ix::U((p) as usize)].hh_b0();
                    self.cond_ptr = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                    self.ls_cond_depth = (self.ls_cond_depth).wrapping_sub(1i32);
                    self.free_node(p, if_node_size);
                }
            } else {
                // §525
                self.if_limit = fi_code;
            }
        }
    }

    /// Here now is the first of the system-dependent routines for file name scanning.
    // §542
    pub fn begin_name(&mut self) {
        self.area_delimiter = 0i32;
        self.ext_delimiter = 0i32;
        self.quoted_filename = false;
    }

    /// And here's the second. The string pool might change as the file name is
    /// being scanned, since a new \.{\\csname} might be entered; therefore we keep
    /// `area_delimiter` and `ext_delimiter` relative to the beginning of the current
    /// string, instead of assigning an absolute address like `pool_ptr` to them.
    // §543
    pub fn more_name(&mut self, mut c: ASCII_code) -> bool {
        let mut more_name: bool = false;
        if (((c == 32i32) && self.stop_at_space) && (!self.quoted_filename)) {
            more_name = false;
        } else {
            if (c == 34i32) {
                {
                    self.quoted_filename = (!self.quoted_filename);
                    more_name = true;
                }
            } else {
                {
                    {
                        if ((self.pool_ptr).wrapping_add(1i32) > pool_size) {
                            self.overflow(259i32, (pool_size).wrapping_sub(self.init_pool_ptr));
                        }
                    }
                    {
                        self.str_pool[crate::ix::U((self.pool_ptr) as usize)] = c;
                        self.pool_ptr = (self.pool_ptr).wrapping_add(1i32);
                    }
                    if (c == 47i32) {
                        {
                            self.area_delimiter = (self.pool_ptr).wrapping_sub(
                                (*self
                                    .str_start
                                    .at::<500001>(crate::ix::U((self.str_ptr) as usize))),
                            );
                            self.ext_delimiter = 0i32;
                        }
                    } else {
                        if (c == 46i32) {
                            self.ext_delimiter = (self.pool_ptr).wrapping_sub(
                                (*self
                                    .str_start
                                    .at::<500001>(crate::ix::U((self.str_ptr) as usize))),
                            );
                        }
                    }
                    more_name = true;
                }
            }
        }
        more_name
    }

    /// The third.
    // §544
    pub fn end_name(&mut self) {
        let mut temp_str: str_number = 0; // §544
        let mut j: pool_pointer = 0; // §544
        let mut s: pool_pointer = 0; // §544
        let mut t: pool_pointer = 0; // §544
        let mut must_quote: bool = false; // §544
        if ((self.str_ptr).wrapping_add(3i32) > max_strings) {
            self.overflow(260i32, (max_strings).wrapping_sub(self.init_str_ptr));
        }
        {
            if ((self.pool_ptr).wrapping_add(6i32) > pool_size) {
                self.overflow(259i32, (pool_size).wrapping_sub(self.init_pool_ptr));
            }
        }
        if (self.area_delimiter != 0i32) {
            {
                must_quote = false;
                s = (*self
                    .str_start
                    .at::<500001>(crate::ix::U((self.str_ptr) as usize)));
                t = (*self
                    .str_start
                    .at::<500001>(crate::ix::U((self.str_ptr) as usize)))
                .wrapping_add(self.area_delimiter);
                j = s;
                while ((!must_quote) && (j < t)) {
                    {
                        must_quote =
                            ((*self.str_pool.at::<6250001>(crate::ix::U((j) as usize))) == 32i32);
                        j = (j).wrapping_add(1i32);
                    }
                }
                if must_quote {
                    {
                        {
                            let __for_end_6 = t;
                            j = (self.pool_ptr).wrapping_sub(1i32);
                            while j >= __for_end_6 {
                                {
                                    let __v448 =
                                        (*self.str_pool.at::<6250001>(crate::ix::U((j) as usize)));
                                    self.str_pool
                                        [crate::ix::U(((j).wrapping_add(2i32)) as usize)] = __v448;
                                }
                                j = j.wrapping_sub(1);
                            }
                        }
                        self.str_pool[crate::ix::U(((t).wrapping_add(1i32)) as usize)] = 34i32;
                        {
                            let __for_end_6 = s;
                            j = (t).wrapping_sub(1i32);
                            while j >= __for_end_6 {
                                {
                                    let __v449 =
                                        (*self.str_pool.at::<6250001>(crate::ix::U((j) as usize)));
                                    self.str_pool
                                        [crate::ix::U(((j).wrapping_add(1i32)) as usize)] = __v449;
                                }
                                j = j.wrapping_sub(1);
                            }
                        }
                        self.str_pool[crate::ix::U((s) as usize)] = 34i32;
                        if (self.ext_delimiter != 0i32) {
                            self.ext_delimiter = (self.ext_delimiter).wrapping_add(2i32);
                        }
                        self.area_delimiter = (self.area_delimiter).wrapping_add(2i32);
                        self.pool_ptr = (self.pool_ptr).wrapping_add(2i32);
                    }
                }
            }
        }
        s = (*self
            .str_start
            .at::<500001>(crate::ix::U((self.str_ptr) as usize)))
        .wrapping_add(self.area_delimiter);
        if (self.ext_delimiter == 0i32) {
            t = self.pool_ptr;
        } else {
            t = ((*self
                .str_start
                .at::<500001>(crate::ix::U((self.str_ptr) as usize)))
            .wrapping_add(self.ext_delimiter))
            .wrapping_sub(1i32);
        }
        must_quote = false;
        j = s;
        while ((!must_quote) && (j < t)) {
            {
                must_quote = ((*self.str_pool.at::<6250001>(crate::ix::U((j) as usize))) == 32i32);
                j = (j).wrapping_add(1i32);
            }
        }
        if must_quote {
            {
                {
                    let __for_end_4 = t;
                    j = (self.pool_ptr).wrapping_sub(1i32);
                    while j >= __for_end_4 {
                        {
                            let __v450 = (*self.str_pool.at::<6250001>(crate::ix::U((j) as usize)));
                            self.str_pool[crate::ix::U(((j).wrapping_add(2i32)) as usize)] = __v450;
                        }
                        j = j.wrapping_sub(1);
                    }
                }
                self.str_pool[crate::ix::U(((t).wrapping_add(1i32)) as usize)] = 34i32;
                {
                    let __for_end_4 = s;
                    j = (t).wrapping_sub(1i32);
                    while j >= __for_end_4 {
                        {
                            let __v451 = (*self.str_pool.at::<6250001>(crate::ix::U((j) as usize)));
                            self.str_pool[crate::ix::U(((j).wrapping_add(1i32)) as usize)] = __v451;
                        }
                        j = j.wrapping_sub(1);
                    }
                }
                self.str_pool[crate::ix::U((s) as usize)] = 34i32;
                if (self.ext_delimiter != 0i32) {
                    self.ext_delimiter = (self.ext_delimiter).wrapping_add(2i32);
                }
                self.pool_ptr = (self.pool_ptr).wrapping_add(2i32);
            }
        }
        if (self.ext_delimiter != 0i32) {
            {
                s = ((*self
                    .str_start
                    .at::<500001>(crate::ix::U((self.str_ptr) as usize)))
                .wrapping_add(self.ext_delimiter))
                .wrapping_sub(1i32);
                t = self.pool_ptr;
                must_quote = false;
                j = s;
                while ((!must_quote) && (j < t)) {
                    {
                        must_quote =
                            ((*self.str_pool.at::<6250001>(crate::ix::U((j) as usize))) == 32i32);
                        j = (j).wrapping_add(1i32);
                    }
                }
                if must_quote {
                    {
                        self.str_pool[crate::ix::U(((t).wrapping_add(1i32)) as usize)] = 34i32;
                        {
                            let __for_end_6 = s;
                            j = (t).wrapping_sub(1i32);
                            while j >= __for_end_6 {
                                {
                                    let __v452 =
                                        (*self.str_pool.at::<6250001>(crate::ix::U((j) as usize)));
                                    self.str_pool
                                        [crate::ix::U(((j).wrapping_add(1i32)) as usize)] = __v452;
                                }
                                j = j.wrapping_sub(1);
                            }
                        }
                        self.str_pool[crate::ix::U((s) as usize)] = 34i32;
                        self.pool_ptr = (self.pool_ptr).wrapping_add(2i32);
                    }
                }
            }
        }
        if (self.area_delimiter == 0i32) {
            self.cur_area = 345i32;
        } else {
            {
                self.cur_area = self.str_ptr;
                {
                    let __ix453 = (self.str_ptr).wrapping_add(1i32);
                    let __v454 = (*self
                        .str_start
                        .at::<500001>(crate::ix::U((self.str_ptr) as usize)))
                    .wrapping_add(self.area_delimiter);
                    self.str_start[crate::ix::U((__ix453) as usize)] = __v454;
                }
                self.str_ptr = (self.str_ptr).wrapping_add(1i32);
                temp_str = self.search_string(self.cur_area);
                if (temp_str > 0i32) {
                    {
                        self.cur_area = temp_str;
                        self.str_ptr = (self.str_ptr).wrapping_sub(1i32);
                        {
                            let __for_end_6 = (self.pool_ptr).wrapping_sub(1i32);
                            j = (*self.str_start.at::<500001>(crate::ix::U(
                                ((self.str_ptr).wrapping_add(1i32)) as usize,
                            )));
                            while j <= __for_end_6 {
                                {
                                    {
                                        let __ix455 = (j).wrapping_sub(self.area_delimiter);
                                        let __v456 = (*self
                                            .str_pool
                                            .at::<6250001>(crate::ix::U((j) as usize)));
                                        self.str_pool[crate::ix::U((__ix455) as usize)] = __v456;
                                    }
                                }
                                j = j.wrapping_add(1);
                            }
                        }
                        self.pool_ptr = (self.pool_ptr).wrapping_sub(self.area_delimiter);
                    }
                }
            }
        }
        if (self.ext_delimiter == 0i32) {
            {
                self.cur_ext = 345i32;
                self.cur_name = self.slow_make_string();
            }
        } else {
            {
                self.cur_name = self.str_ptr;
                {
                    let __ix457 = (self.str_ptr).wrapping_add(1i32);
                    let __v458 = (((*self
                        .str_start
                        .at::<500001>(crate::ix::U((self.str_ptr) as usize)))
                    .wrapping_add(self.ext_delimiter))
                    .wrapping_sub(self.area_delimiter))
                    .wrapping_sub(1i32);
                    self.str_start[crate::ix::U((__ix457) as usize)] = __v458;
                }
                self.str_ptr = (self.str_ptr).wrapping_add(1i32);
                self.cur_ext = self.make_string();
                self.str_ptr = (self.str_ptr).wrapping_sub(1i32);
                temp_str = self.search_string(self.cur_name);
                if (temp_str > 0i32) {
                    {
                        self.cur_name = temp_str;
                        self.str_ptr = (self.str_ptr).wrapping_sub(1i32);
                        {
                            let __for_end_6 = (self.pool_ptr).wrapping_sub(1i32);
                            j = (*self.str_start.at::<500001>(crate::ix::U(
                                ((self.str_ptr).wrapping_add(1i32)) as usize,
                            )));
                            while j <= __for_end_6 {
                                {
                                    {
                                        let __ix459 = (((j).wrapping_sub(self.ext_delimiter))
                                            .wrapping_add(self.area_delimiter))
                                        .wrapping_add(1i32);
                                        let __v460 = (*self
                                            .str_pool
                                            .at::<6250001>(crate::ix::U((j) as usize)));
                                        self.str_pool[crate::ix::U((__ix459) as usize)] = __v460;
                                    }
                                }
                                j = j.wrapping_add(1);
                            }
                        }
                        self.pool_ptr = (((self.pool_ptr).wrapping_sub(self.ext_delimiter))
                            .wrapping_add(self.area_delimiter))
                        .wrapping_add(1i32);
                    }
                }
                self.cur_ext = self.slow_make_string();
            }
        }
    }

    /// Another system-dependent routine is needed to convert three internal
    /// \TeX\ strings
    /// into the `name_of_file` value that is used to open files. The present code
    /// allows both lowercase and uppercase letters in the file name.
    // §546
    pub fn pack_file_name(&mut self, mut n: str_number, mut a: str_number, mut e: str_number) {
        let mut k: i32 = 0; // §546
        let mut c: ASCII_code = 0; // §546
        let mut j: pool_pointer = 0; // §546
        k = 0i32;
        {
            let __for_end_2 = (*self
                .str_start
                .at::<500001>(crate::ix::U(((a).wrapping_add(1i32)) as usize)))
            .wrapping_sub(1i32);
            j = (*self.str_start.at::<500001>(crate::ix::U((a) as usize)));
            while j <= __for_end_2 {
                {
                    c = (*self.str_pool.at::<6250001>(crate::ix::U((j) as usize)));
                    if (!(c == 34i32)) {
                        {
                            k = (k).wrapping_add(1i32);
                            if (k <= file_name_size) {
                                {
                                    let __v461 = self.xchr[crate::ix::U((c) as usize)];
                                    self.name_of_file[crate::ix::U(((k) - 1) as usize)] = __v461;
                                }
                            }
                        }
                    }
                }
                j = j.wrapping_add(1);
            }
        }
        {
            let __for_end_2 = (*self
                .str_start
                .at::<500001>(crate::ix::U(((n).wrapping_add(1i32)) as usize)))
            .wrapping_sub(1i32);
            j = (*self.str_start.at::<500001>(crate::ix::U((n) as usize)));
            while j <= __for_end_2 {
                {
                    c = (*self.str_pool.at::<6250001>(crate::ix::U((j) as usize)));
                    if (!(c == 34i32)) {
                        {
                            k = (k).wrapping_add(1i32);
                            if (k <= file_name_size) {
                                {
                                    let __v462 = self.xchr[crate::ix::U((c) as usize)];
                                    self.name_of_file[crate::ix::U(((k) - 1) as usize)] = __v462;
                                }
                            }
                        }
                    }
                }
                j = j.wrapping_add(1);
            }
        }
        {
            let __for_end_2 = (*self
                .str_start
                .at::<500001>(crate::ix::U(((e).wrapping_add(1i32)) as usize)))
            .wrapping_sub(1i32);
            j = (*self.str_start.at::<500001>(crate::ix::U((e) as usize)));
            while j <= __for_end_2 {
                {
                    c = (*self.str_pool.at::<6250001>(crate::ix::U((j) as usize)));
                    if (!(c == 34i32)) {
                        {
                            k = (k).wrapping_add(1i32);
                            if (k <= file_name_size) {
                                {
                                    let __v463 = self.xchr[crate::ix::U((c) as usize)];
                                    self.name_of_file[crate::ix::U(((k) - 1) as usize)] = __v463;
                                }
                            }
                        }
                    }
                }
                j = j.wrapping_add(1);
            }
        }
        if (k <= file_name_size) {
            self.name_length = k;
        } else {
            self.name_length = file_name_size;
        }
        {
            let __for_end_2 = file_name_size;
            k = (self.name_length).wrapping_add(1i32);
            while k <= __for_end_2 {
                self.name_of_file[crate::ix::U(((k) - 1) as usize)] = b' ';
                k = k.wrapping_add(1);
            }
        }
    }

    /// Here is the messy routine that was just mentioned. It sets `name_of_file`
    /// from the first `n` characters of `TEX_format_default`, followed by
    /// `buffer[a..b]`, followed by the last `format_ext_length` characters of
    /// `TEX_format_default`.
    /// We dare not give error messages here, since \TeX\ calls this routine before
    /// the `error` routine is ready to roll. Instead, we simply drop excess characters,
    /// since the error will be detected in another way when a strange file name
    /// isn't found.
    // §550
    pub fn pack_buffered_name(&mut self, mut n: small_number, mut a: i32, mut b: i32) {
        let mut k: i32 = 0; // §550
        let mut c: ASCII_code = 0; // §550
        let mut j: i32 = 0; // §550
        if ((((n).wrapping_add(b)).wrapping_sub(a)).wrapping_add(5i32) > file_name_size) {
            b = (((a).wrapping_add(file_name_size)).wrapping_sub(n)).wrapping_sub(5i32);
        }
        k = 0i32;
        {
            let __for_end_2 = n;
            j = 1i32;
            while j <= __for_end_2 {
                {
                    c = (*self.xord.at::<256>(crate::ix::U(
                        (self.TEX_format_default[crate::ix::U(((j) - 1) as usize)]) as usize,
                    )));
                    if (!(c == 34i32)) {
                        {
                            k = (k).wrapping_add(1i32);
                            if (k <= file_name_size) {
                                {
                                    let __v464 = self.xchr[crate::ix::U((c) as usize)];
                                    self.name_of_file[crate::ix::U(((k) - 1) as usize)] = __v464;
                                }
                            }
                        }
                    }
                }
                j = j.wrapping_add(1);
            }
        }
        {
            let __for_end_2 = b;
            j = a;
            while j <= __for_end_2 {
                {
                    c = (*self.buffer.at::<200001>(crate::ix::U((j) as usize)));
                    if (!(c == 34i32)) {
                        {
                            k = (k).wrapping_add(1i32);
                            if (k <= file_name_size) {
                                {
                                    let __v465 = self.xchr[crate::ix::U((c) as usize)];
                                    self.name_of_file[crate::ix::U(((k) - 1) as usize)] = __v465;
                                }
                            }
                        }
                    }
                }
                j = j.wrapping_add(1);
            }
        }
        {
            let __for_end_2 = format_default_length;
            j = 17i32;
            while j <= __for_end_2 {
                {
                    c = (*self.xord.at::<256>(crate::ix::U(
                        (self.TEX_format_default[crate::ix::U(((j) - 1) as usize)]) as usize,
                    )));
                    if (!(c == 34i32)) {
                        {
                            k = (k).wrapping_add(1i32);
                            if (k <= file_name_size) {
                                {
                                    let __v466 = self.xchr[crate::ix::U((c) as usize)];
                                    self.name_of_file[crate::ix::U(((k) - 1) as usize)] = __v466;
                                }
                            }
                        }
                    }
                }
                j = j.wrapping_add(1);
            }
        }
        if (k <= file_name_size) {
            self.name_length = k;
        } else {
            self.name_length = file_name_size;
        }
        {
            let __for_end_2 = file_name_size;
            k = (self.name_length).wrapping_add(1i32);
            while k <= __for_end_2 {
                self.name_of_file[crate::ix::U(((k) - 1) as usize)] = b' ';
                k = k.wrapping_add(1);
            }
        }
    }

    /// Operating systems often make it possible to determine the exact name (and
    /// possible version number) of a file that has been opened. The following routine,
    /// which simply makes a \TeX\ string from the value of `name_of_file`, should
    /// ideally be changed to deduce the full name of file~`f`, which is the file
    /// most recently opened, if it is possible to do this in a \PASCAL\ program.
    /// This routine might be called after string memory has overflowed, hence
    /// we dare not use ``str_room`'.
    // §552
    pub fn make_name_string(&mut self) -> str_number {
        let mut make_name_string: str_number = 0;
        let mut k: i32 = 0; // §552
        let mut save_area_delimiter: pool_pointer = 0; // §552
        let mut save_ext_delimiter: pool_pointer = 0; // §552
        let mut save_name_in_progress: bool = false; // §552
        let mut save_stop_at_space: bool = false; // §552
        if ((((self.pool_ptr).wrapping_add(self.name_length) > pool_size)
            || (self.str_ptr == max_strings))
            || ((self.pool_ptr).wrapping_sub(
                (*self
                    .str_start
                    .at::<500001>(crate::ix::U((self.str_ptr) as usize))),
            ) > 0i32))
        {
            make_name_string = 63i32;
        } else {
            {
                {
                    let __for_end_4 = self.name_length;
                    k = 1i32;
                    while k <= __for_end_4 {
                        {
                            {
                                let __ix467 = self.pool_ptr;
                                let __v468 = (*self.xord.at::<256>(crate::ix::U(
                                    (self.name_of_file[crate::ix::U(((k) - 1) as usize)]) as usize,
                                )));
                                self.str_pool[crate::ix::U((__ix467) as usize)] = __v468;
                            }
                            self.pool_ptr = (self.pool_ptr).wrapping_add(1i32);
                        }
                        k = k.wrapping_add(1);
                    }
                }
                make_name_string = self.make_string();
                save_area_delimiter = self.area_delimiter;
                save_ext_delimiter = self.ext_delimiter;
                save_name_in_progress = self.name_in_progress;
                save_stop_at_space = self.stop_at_space;
                self.name_in_progress = true;
                self.begin_name();
                self.stop_at_space = false;
                k = 1i32;
                while ((k <= self.name_length)
                    && self
                        .more_name(((self.name_of_file[crate::ix::U(((k) - 1) as usize)]) as i32)))
                {
                    k = (k).wrapping_add(1i32);
                }
                self.stop_at_space = save_stop_at_space;
                self.end_name();
                self.name_in_progress = save_name_in_progress;
                self.area_delimiter = save_area_delimiter;
                self.ext_delimiter = save_ext_delimiter;
            }
        }
        make_name_string
    }

    /// Now let's consider the ``driver''
    /// routines by which \TeX\ deals with file names
    /// in a system-independent manner.  First comes a procedure that looks for a
    /// file name in the input by calling `get_x_token` for the information.
    // §553
    pub fn scan_file_name(&mut self) {
        let mut save_warning_index: halfword = 0; // §553
        'l_done_f: {
            save_warning_index = self.warning_index;
            self.warning_index = self.cur_cs;
            // §431
            loop {
                self.get_x_token();
                if ((self.cur_cmd != spacer) && (self.cur_cmd != relax)) {
                    break;
                }
            }
            // §553
            self.back_input();
            if (self.cur_cmd == left_brace) {
                self.scan_file_name_braced();
            } else {
                {
                    self.name_in_progress = true;
                    self.begin_name();
                    // §433
                    loop {
                        self.get_x_token();
                        if (self.cur_cmd != spacer) {
                            break;
                        }
                    }
                    // §553
                    while true {
                        {
                            if ((self.cur_cmd > other_char) || (self.cur_chr > 255i32)) {
                                {
                                    self.back_input();
                                    break 'l_done_f;
                                }
                            }
                            if (((self.cur_chr == 32i32)
                                && (self.cur_input.state_field != token_list))
                                && (self.cur_input.loc_field > self.cur_input.limit_field))
                            {
                                break 'l_done_f;
                            }
                            if (!self.more_name(self.cur_chr)) {
                                break 'l_done_f;
                            }
                            self.get_x_token();
                        }
                    }
                }
            }
        }
        self.end_name();
        self.name_in_progress = false;
        self.warning_index = save_warning_index;
    }

    /// Here is a routine that manufactures the output file names, assuming that
    /// `job_name<>0`. It ignores and changes the current settings of `cur_area`
    /// and `cur_ext`.
    // §556
    pub fn pack_job_name(&mut self, mut s: str_number) {
        self.cur_area = 345i32;
        self.cur_ext = s;
        self.cur_name = self.job_name;
        self.pack_file_name(self.cur_name, self.cur_area, self.cur_ext);
    }

    /// If some trouble arises when \TeX\ tries to open a file, the following
    /// routine calls upon the user to supply another file name. Parameter~`s`
    /// is used in the error message to identify the type of file; parameter~`e`
    /// is the default extension if none is given. Upon exit from the routine,
    /// variables `cur_name`, `cur_area`, `cur_ext`, and `name_of_file` are
    /// ready for another attempt at file opening.
    // §557
    pub fn prompt_file_name(&mut self, mut s: str_number, mut e: str_number) {
        let mut k: i32 = 0; // §557
        let mut saved_cur_name: str_number = 0; // §557
        let mut saved_cur_ext: str_number = 0; // §557
        let mut saved_cur_area: str_number = 0; // §557
        if (self.interaction == scroll_mode) {}
        if (s == 952i32) {
            {
                self.dg_mark();
                if (self.interaction == error_stop_mode) {}
                if self.file_line_error_style_p {
                    self.print_file_line();
                } else {
                    self.print_nl(264i32);
                }
                self.print(953i32);
            }
        } else {
            {
                self.dg_mark();
                if (self.interaction == error_stop_mode) {}
                if self.file_line_error_style_p {
                    self.print_file_line();
                } else {
                    self.print_nl(264i32);
                }
                self.print(954i32);
            }
        }
        self.print_file_name(self.cur_name, self.cur_area, self.cur_ext);
        self.print(955i32);
        if ((e == 956i32) || (e == 345i32)) {
            self.show_context();
        }
        self.print_ln();
        self.print_prompt_file_name_help_msg();
        if (e != 345i32) {
            {
                self.print(957i32);
                self.print(e);
                self.print(39i32);
            }
        }
        self.print(41i32);
        self.print_ln();
        self.print_nl(958i32);
        self.print(s);
        if (self.interaction < scroll_mode) {
            self.fatal_error(959i32);
        }
        saved_cur_name = self.cur_name;
        saved_cur_ext = self.cur_ext;
        saved_cur_area = self.cur_area;
        crate::system::break_in(&mut self.term_in, true);
        {
            self.print(660i32);
            self.term_input();
        }
        // §558
        {
            'l_done_f: {
                self.begin_name();
                k = self.first;
                while (((*self.buffer.at::<200001>(crate::ix::U((k) as usize))) == 32i32)
                    && (k < self.last))
                {
                    k = (k).wrapping_add(1i32);
                }
                while true {
                    {
                        if (k == self.last) {
                            break 'l_done_f;
                        }
                        if (!self
                            .more_name((*self.buffer.at::<200001>(crate::ix::U((k) as usize)))))
                        {
                            break 'l_done_f;
                        }
                        k = (k).wrapping_add(1i32);
                    }
                }
            }
            self.end_name();
        }
        // §557
        if ((((*self
            .str_start
            .at::<500001>(crate::ix::U(((self.cur_name).wrapping_add(1i32)) as usize)))
        .wrapping_sub(
            (*self
                .str_start
                .at::<500001>(crate::ix::U((self.cur_name) as usize))),
        ) == 0i32)
            && (self.cur_ext == 345i32))
            && (self.cur_area == 345i32))
        {
            {
                self.cur_name = saved_cur_name;
                self.cur_ext = saved_cur_ext;
                self.cur_area = saved_cur_area;
            }
        } else {
            if (self.cur_ext == 345i32) {
                self.cur_ext = e;
            }
        }
        self.pack_file_name(self.cur_name, self.cur_area, self.cur_ext);
    }

    /// The `open_log_file` routine is used to open the transcript file and to help
    /// it catch up to what has previously been printed on the terminal.
    // §561
    pub fn open_log_file(&mut self) {
        let mut old_setting: i32 = 0; // §561
        let mut k: i32 = 0; // §561
        let mut l: i32 = 0; // §561
        let mut months: [u8; 36] = [0u8; 36]; // §561
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        old_setting = self.selector;
        if (self.job_name == 0i32) {
            self.job_name = self.get_job_name(962i32);
        }
        self.pack_job_name(963i32);
        self.recorder_change_filename();
        self.pack_job_name(964i32);
        while (!{
            let mut __f0 = ::core::mem::take(&mut self.log_file);
            let __r = self.a_open_out(&mut __f0);
            self.log_file = __f0;
            __r
        }) {
            // §562
            {
                self.selector = term_only;
                self.prompt_file_name(966i32, 964i32);
            }
        }
        // §561
        self.log_name = {
            let mut __f0 = ::core::mem::take(&mut self.log_file);
            let __r = self.a_make_name_string(&mut __f0);
            self.log_file = __f0;
            __r
        };
        self.selector = log_only;
        self.log_opened = true;
        // §563
        {
            {
                crate::system::wr_str(&mut self.log_file, "This is pdfTeX, Version 3.141592653");
                crate::system::wr_str(&mut self.log_file, "-2.6");
                crate::system::wr_str(&mut self.log_file, "-1.40.29");
            }
            self.wlog_version_string();
            self.slow_print(self.format_ident);
            self.print(967i32);
            self.print_int(((self.sys_day) as i64));
            self.print_char(32i32);
            crate::system::copy_str(&mut months, "JANFEBMARAPRMAYJUNJULAUGSEPOCTNOVDEC");
            {
                let __for_end_3 = (3i32).wrapping_mul(self.sys_month);
                k = ((3i32).wrapping_mul(self.sys_month)).wrapping_sub(2i32);
                while k <= __for_end_3 {
                    {
                        let __w0 = months[crate::ix::U(((k) - 1) as usize)];
                        crate::system::wr_char(&mut self.log_file, __w0);
                    }
                    k = k.wrapping_add(1);
                }
            }
            self.print_char(32i32);
            self.print_int(((self.sys_year) as i64));
            self.print_char(32i32);
            self.print_two((self.sys_time / 60i32));
            self.print_char(58i32);
            self.print_two((self.sys_time % 60i32));
            if (self.eTeX_mode == 1i32) {
                {
                    {
                        crate::system::wr_ln(&mut self.log_file);
                    }
                    {
                        crate::system::wr_str(&mut self.log_file, "entering extended mode");
                    }
                }
            }
            if self.shellenabledp {
                {
                    {
                        crate::system::wr_ln(&mut self.log_file);
                    }
                    {
                        let __w0 = b' ';
                        crate::system::wr_char(&mut self.log_file, __w0);
                    }
                    if self.restrictedshell {
                        {
                            {
                                crate::system::wr_str(&mut self.log_file, "restricted ");
                            }
                        }
                    }
                    {
                        crate::system::wr_str(&mut self.log_file, "\\write18 enabled.");
                    }
                }
            }
            if self.file_line_error_style_p {
                {
                    {
                        crate::system::wr_ln(&mut self.log_file);
                    }
                    {
                        crate::system::wr_str(
                            &mut self.log_file,
                            " file:line:error style messages enabled.",
                        );
                    }
                }
            }
            if self.parse_first_line_p {
                {
                    {
                        crate::system::wr_ln(&mut self.log_file);
                    }
                    {
                        crate::system::wr_str(&mut self.log_file, " %&-line parsing enabled.");
                    }
                }
            }
            if self.translate_filename_p {
                {
                    {
                        crate::system::wr_ln(&mut self.log_file);
                    }
                    {
                        crate::system::wr_str(&mut self.log_file, " (");
                    }
                    self.wlog_translate_filename();
                    {
                        let __w0 = b')';
                        crate::system::wr_char(&mut self.log_file, __w0);
                    }
                }
            }
        }
        // §561
        if self.mltex_enabled_p {
            {
                {
                    crate::system::wr_ln(&mut self.log_file);
                }
                {
                    crate::system::wr_str(&mut self.log_file, "MLTeX v2.2 enabled");
                }
            }
        }
        if self.enctex_enabled_p {
            {
                {
                    crate::system::wr_ln(&mut self.log_file);
                }
                {
                    crate::system::wr_str(&mut self.log_file, " encTeX v. Jun. 2004");
                }
                {
                    crate::system::wr_str(&mut self.log_file, ", reencoding enabled");
                }
                if self.translate_filename_p {
                    {
                        {
                            crate::system::wr_ln(&mut self.log_file);
                        }
                        {
                            crate::system::wr_str(
                                &mut self.log_file,
                                " (\\xordcode, \\xchrcode, \\xprncode overridden by TCX)",
                            );
                        }
                    }
                }
            }
        }
        {
            let __ix469 = self.input_ptr;
            let __v470 = self.cur_input;
            self.input_stack[crate::ix::U((__ix469) as usize)] = __v470;
        }
        self.print_nl(965i32);
        l = (*self.input_stack.at::<10001>(crate::ix::U((0i32) as usize))).limit_field;
        if ((*self.buffer.at::<200001>(crate::ix::U((l) as usize)))
            == __av_eqtb[crate::ix::U(((29325i32) - 1) as usize)].int())
        {
            l = (l).wrapping_sub(1i32);
        }
        {
            let __for_end_2 = l;
            k = 1i32;
            while k <= __for_end_2 {
                self.print((*self.buffer.at::<200001>(crate::ix::U((k) as usize))));
                k = k.wrapping_add(1);
            }
        }
        self.print_ln();
        self.selector = (old_setting).wrapping_add(2i32);
    }

    /// Let's turn now to the procedure that is used to initiate file reading
    /// when an `\.{\\input}' command is being processed.
    /// Beware: For historic reasons, this code foolishly conserves a tiny bit
    /// of string pool space; but that can confuse the interactive `\.E' option.
    // §564
    pub fn start_input(&mut self) {
        let mut temp_str: str_number = 0; // §564
        let mut v: halfword = 0; // §564
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        'l_done_f: {
            self.scan_file_name();
            self.pack_file_name(self.cur_name, self.cur_area, self.cur_ext);
            while true {
                {
                    self.begin_file_reading();
                    self.set_tex_input_type(true);
                    if (self.kpse_in_name_ok() && {
                        let mut __f0 = ::core::mem::take(
                            &mut self.input_file
                                [crate::ix::U(((self.cur_input.index_field) - 1) as usize)],
                        );
                        let __r = self.a_open_in(&mut __f0);
                        self.input_file
                            [crate::ix::U(((self.cur_input.index_field) - 1) as usize)] = __f0;
                        __r
                    }) {
                        break 'l_done_f;
                    }
                    self.end_file_reading();
                    self.prompt_file_name(952i32, 345i32);
                }
            }
        }
        self.cur_input.name_field = {
            let mut __f0 = ::core::mem::take(
                &mut self.input_file[crate::ix::U(((self.cur_input.index_field) - 1) as usize)],
            );
            let __r = self.a_make_name_string(&mut __f0);
            self.input_file[crate::ix::U(((self.cur_input.index_field) - 1) as usize)] = __f0;
            __r
        };
        {
            let __ix471 = self.in_open;
            let __v472 = self.make_full_name_string();
            self.full_source_filename_stack[crate::ix::U((__ix471) as usize)] = __v472;
        }
        if (self.cur_input.name_field == (self.str_ptr).wrapping_sub(1i32)) {
            {
                temp_str = self.search_string(self.cur_input.name_field);
                if (temp_str > 0i32) {
                    {
                        self.cur_input.name_field = temp_str;
                        {
                            self.str_ptr = (self.str_ptr).wrapping_sub(1i32);
                            self.pool_ptr = (*self
                                .str_start
                                .at::<500001>(crate::ix::U((self.str_ptr) as usize)));
                        }
                    }
                }
            }
        }
        if (self.job_name == 0i32) {
            {
                self.job_name = self.get_job_name(self.cur_name);
                self.open_log_file();
            }
        }
        if ((self.term_offset).wrapping_add(
            (*self.str_start.at::<500001>(crate::ix::U(
                ((*self
                    .full_source_filename_stack
                    .at::<16>(crate::ix::U((self.in_open) as usize)))
                .wrapping_add(1i32)) as usize,
            )))
            .wrapping_sub(
                (*self.str_start.at::<500001>(crate::ix::U(
                    (*self
                        .full_source_filename_stack
                        .at::<16>(crate::ix::U((self.in_open) as usize)))
                        as usize,
                ))),
            ),
        ) > (self.max_print_line).wrapping_sub(2i32))
        {
            self.print_ln();
        } else {
            if ((self.term_offset > 0i32) || (self.file_offset > 0i32)) {
                self.print_char(32i32);
            }
        }
        self.print_char(40i32);
        self.open_parens = (self.open_parens).wrapping_add(1i32);
        self.slow_print(
            (*self
                .full_source_filename_stack
                .at::<16>(crate::ix::U((self.in_open) as usize))),
        );
        crate::system::break_out(&mut self.term_out);
        if (__av_eqtb[crate::ix::U(((29335i32) - 1) as usize)].int() > 0i32) {
            {
                self.begin_diagnostic();
                self.print_ln();
                self.print_char(126i32);
                v = (self.input_ptr).wrapping_sub(1i32);
                if (v < __av_eqtb[crate::ix::U(((29335i32) - 1) as usize)].int()) {
                    while (v > 0i32) {
                        {
                            self.print_char(46i32);
                            v = (v).wrapping_sub(1i32);
                        }
                    }
                } else {
                    self.print_char(126i32);
                }
                self.slow_print(968i32);
                self.slow_print(self.cur_name);
                self.slow_print(self.cur_ext);
                self.print_ln();
                self.end_diagnostic(false);
            }
        }
        self.cur_input.state_field = new_line;
        // §1918
        {
            self.synctex_tag_counter = (self.synctex_tag_counter).wrapping_add(1i32);
            self.cur_input.synctex_tag_field = self.synctex_tag_counter;
            if (self.cur_input.synctex_tag_field <= ls_tag_size) {
                {
                    let __ix473 = self.cur_input.synctex_tag_field;
                    let __v474 = (*self
                        .full_source_filename_stack
                        .at::<16>(crate::ix::U((self.in_open) as usize)));
                    self.ls_tag_file[crate::ix::U((__ix473) as usize)] = __v474;
                }
            }
            if (self.synctex_state != synctex_is_off) {
                {
                    self.synctex_node_counter = (self.synctex_node_counter).wrapping_add(1i32);
                    self.cur_input.synctex_node_tag_field = self.synctex_node_counter;
                }
            }
        }
        // §564
        self.synctex_start_input();
        // §565
        {
            self.line = 1i32;
            if {
                let mut __f0 = ::core::mem::take(
                    &mut self.input_file[crate::ix::U(((self.cur_input.index_field) - 1) as usize)],
                );
                let __r = self.input_ln(&mut __f0, false);
                self.input_file[crate::ix::U(((self.cur_input.index_field) - 1) as usize)] = __f0;
                __r
            } {}
            self.firm_up_the_line();
            if ((__av_eqtb[crate::ix::U(((29325i32) - 1) as usize)].int() < 0i32)
                || (__av_eqtb[crate::ix::U(((29325i32) - 1) as usize)].int() > 255i32))
            {
                self.cur_input.limit_field = (self.cur_input.limit_field).wrapping_sub(1i32);
            } else {
                {
                    let __ix475 = self.cur_input.limit_field;
                    let __v476 = __av_eqtb[crate::ix::U(((29325i32) - 1) as usize)].int();
                    self.buffer[crate::ix::U((__ix475) as usize)] = __v476;
                }
            }
            self.first = (self.cur_input.limit_field).wrapping_add(1i32);
            self.cur_input.loc_field = self.cur_input.start_field;
        }
    }

    /// The function `effective_char_info` is equivalent to `char_info`,
    /// except it will return `null_character` if neither the character `c`
    /// exists in font `f` nor is there a substitution definition for `c`.
    /// (For these cases `char_info` using `effective_char` will access an
    /// undefined or invalid `font_info` entry.  See the documentation of
    /// `effective_char` for more information.)
    /// @<Declare additional functions for ML\TeX
    // §1900
    #[inline(always)]
    pub fn effective_char_info(
        &mut self,
        mut f: internal_font_number,
        mut c: quarterword,
    ) -> four_quarters {
        let mut effective_char_info: four_quarters = four_quarters::default();
        let mut ci: four_quarters = four_quarters::default(); // §1900
        let mut base_c: i32 = 0; // §1900
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        'l_exit_f: {
            if (!self.mltex_enabled_p) {
                {
                    effective_char_info = (*self.font_info.at::<8000001>(crate::ix::U(
                        ((*self.char_base.at::<9001>(crate::ix::U((f) as usize))).wrapping_add(c))
                            as usize,
                    )))
                    .qqqq();
                    break 'l_exit_f;
                }
            }
            if ((*self.font_ec.at::<9001>(crate::ix::U((f) as usize))) >= c) {
                if ((*self.font_bc.at::<9001>(crate::ix::U((f) as usize))) <= c) {
                    {
                        ci = (*self.font_info.at::<8000001>(crate::ix::U(
                            ((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))
                                .wrapping_add(c)) as usize,
                        )))
                        .qqqq();
                        if (ci.b0() > min_quarterword) {
                            {
                                effective_char_info = ci;
                                break 'l_exit_f;
                            }
                        }
                    }
                }
            }
            if (c >= __av_eqtb[crate::ix::U(((29332i32) - 1) as usize)].int()) {
                if (c <= __av_eqtb[crate::ix::U(((29333i32) - 1) as usize)].int()) {
                    if (__av_eqtb
                        [crate::ix::U((((char_sub_code_base).wrapping_add(c)) - 1) as usize)]
                    .hh_rh()
                        > 0i32)
                    {
                        {
                            base_c = (__av_eqtb[crate::ix::U(
                                (((char_sub_code_base).wrapping_add(c)) - 1) as usize,
                            )]
                            .hh_rh()
                                % 256i32);
                            if ((*self.font_ec.at::<9001>(crate::ix::U((f) as usize))) >= base_c) {
                                if ((*self.font_bc.at::<9001>(crate::ix::U((f) as usize)))
                                    <= base_c)
                                {
                                    {
                                        ci = (*self.font_info.at::<8000001>(crate::ix::U(
                                            ((*self
                                                .char_base
                                                .at::<9001>(crate::ix::U((f) as usize)))
                                            .wrapping_add(base_c))
                                                as usize,
                                        )))
                                        .qqqq();
                                        if (ci.b0() > min_quarterword) {
                                            {
                                                effective_char_info = ci;
                                                break 'l_exit_f;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            effective_char_info = self.null_character;
        }
        effective_char_info
    }

    /// \TeX\ checks the information of a \.{TFM} file for validity as the
    /// file is being read in, so that no further checks will be needed when
    /// typesetting is going on. The somewhat tedious subroutine that does this
    /// is called `read_font_info`. It has four parameters: the user font
    /// identifier~`u`, the file name and area strings `nom` and `aire`, and the
    /// ``at'' size~`s`. If `s`~is negative, it's the negative of a scale factor
    /// to be applied to the design size; `s=-1000` is the normal case.
    /// Otherwise `s` will be substituted for the design size; in this
    /// case, `s` must be positive and less than $2048\rm\,pt$
    /// (i.e., it must be less than $2^{27}$ when considered as an integer).
    /// The subroutine opens and closes a global file variable called `tfm_file`.
    /// It returns the value of the internal font number that was just loaded.
    /// If an error is detected, an error message is issued and no font
    /// information is stored; `null_font` is returned in this case.
    /// ...
    // §587
    pub fn read_font_info(
        &mut self,
        mut u: halfword,
        mut nom: str_number,
        mut aire: str_number,
        mut s: scaled,
    ) -> internal_font_number {
        let mut read_font_info: internal_font_number = 0;
        let mut k: font_index = 0; // §587
        let mut name_too_long: bool = false; // §587
        let mut file_opened: bool = false; // §587
        let mut lf: halfword = 0; // §587
        let mut lh: halfword = 0; // §587
        let mut bc: halfword = 0; // §587
        let mut ec: halfword = 0; // §587
        let mut nw: halfword = 0; // §587
        let mut nh: halfword = 0; // §587
        let mut nd: halfword = 0; // §587
        let mut ni: halfword = 0; // §587
        let mut nl: halfword = 0; // §587
        let mut nk: halfword = 0; // §587
        let mut ne: halfword = 0; // §587
        let mut np: halfword = 0; // §587
        let mut f: internal_font_number = 0; // §587
        let mut g: internal_font_number = 0; // §587
        let mut a: eight_bits = 0; // §587
        let mut b: eight_bits = 0; // §587
        let mut c: eight_bits = 0; // §587
        let mut d: eight_bits = 0; // §587
        let mut qw: four_quarters = four_quarters::default(); // §587
        let mut sw: scaled = 0; // §587
        let mut bch_label: i32 = 0; // §587
        let mut bchar: i32 = 0; // §587
        let mut z: scaled = 0; // §587
        let mut alpha: i32 = 0; // §587
        let mut beta: i32 = 0; // §587
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        'l_done_f: {
            'l_L11_f: {
                g = null_font;
                // §590
                file_opened = false;
                name_too_long = (((*self
                    .str_start
                    .at::<500001>(crate::ix::U(((nom).wrapping_add(1i32)) as usize)))
                .wrapping_sub((*self.str_start.at::<500001>(crate::ix::U((nom) as usize))))
                    > 255i32)
                    || ((*self
                        .str_start
                        .at::<500001>(crate::ix::U(((aire).wrapping_add(1i32)) as usize)))
                    .wrapping_sub((*self.str_start.at::<500001>(crate::ix::U((aire) as usize))))
                        > 255i32));
                if name_too_long {
                    break 'l_L11_f;
                }
                self.pack_file_name(nom, aire, 345i32);
                if (!{
                    let mut __f0 = ::core::mem::take(&mut self.tfm_file);
                    let __r = self.b_open_in(&mut __f0);
                    self.tfm_file = __f0;
                    __r
                }) {
                    break 'l_L11_f;
                }
                file_opened = true;
                // §592
                {
                    {
                        lf = self.tfm_file.buf;
                        if (lf > 127i32) {
                            break 'l_L11_f;
                        }
                        crate::system::get_byte(&mut self.tfm_file);
                        lf = ((lf).wrapping_mul(256i32)).wrapping_add(self.tfm_file.buf);
                    }
                    crate::system::get_byte(&mut self.tfm_file);
                    {
                        lh = self.tfm_file.buf;
                        if (lh > 127i32) {
                            break 'l_L11_f;
                        }
                        crate::system::get_byte(&mut self.tfm_file);
                        lh = ((lh).wrapping_mul(256i32)).wrapping_add(self.tfm_file.buf);
                    }
                    crate::system::get_byte(&mut self.tfm_file);
                    {
                        bc = self.tfm_file.buf;
                        if (bc > 127i32) {
                            break 'l_L11_f;
                        }
                        crate::system::get_byte(&mut self.tfm_file);
                        bc = ((bc).wrapping_mul(256i32)).wrapping_add(self.tfm_file.buf);
                    }
                    crate::system::get_byte(&mut self.tfm_file);
                    {
                        ec = self.tfm_file.buf;
                        if (ec > 127i32) {
                            break 'l_L11_f;
                        }
                        crate::system::get_byte(&mut self.tfm_file);
                        ec = ((ec).wrapping_mul(256i32)).wrapping_add(self.tfm_file.buf);
                    }
                    if ((bc > (ec).wrapping_add(1i32)) || (ec > 255i32)) {
                        break 'l_L11_f;
                    }
                    if (bc > 255i32) {
                        {
                            bc = 1i32;
                            ec = 0i32;
                        }
                    }
                    crate::system::get_byte(&mut self.tfm_file);
                    {
                        nw = self.tfm_file.buf;
                        if (nw > 127i32) {
                            break 'l_L11_f;
                        }
                        crate::system::get_byte(&mut self.tfm_file);
                        nw = ((nw).wrapping_mul(256i32)).wrapping_add(self.tfm_file.buf);
                    }
                    crate::system::get_byte(&mut self.tfm_file);
                    {
                        nh = self.tfm_file.buf;
                        if (nh > 127i32) {
                            break 'l_L11_f;
                        }
                        crate::system::get_byte(&mut self.tfm_file);
                        nh = ((nh).wrapping_mul(256i32)).wrapping_add(self.tfm_file.buf);
                    }
                    crate::system::get_byte(&mut self.tfm_file);
                    {
                        nd = self.tfm_file.buf;
                        if (nd > 127i32) {
                            break 'l_L11_f;
                        }
                        crate::system::get_byte(&mut self.tfm_file);
                        nd = ((nd).wrapping_mul(256i32)).wrapping_add(self.tfm_file.buf);
                    }
                    crate::system::get_byte(&mut self.tfm_file);
                    {
                        ni = self.tfm_file.buf;
                        if (ni > 127i32) {
                            break 'l_L11_f;
                        }
                        crate::system::get_byte(&mut self.tfm_file);
                        ni = ((ni).wrapping_mul(256i32)).wrapping_add(self.tfm_file.buf);
                    }
                    crate::system::get_byte(&mut self.tfm_file);
                    {
                        nl = self.tfm_file.buf;
                        if (nl > 127i32) {
                            break 'l_L11_f;
                        }
                        crate::system::get_byte(&mut self.tfm_file);
                        nl = ((nl).wrapping_mul(256i32)).wrapping_add(self.tfm_file.buf);
                    }
                    crate::system::get_byte(&mut self.tfm_file);
                    {
                        nk = self.tfm_file.buf;
                        if (nk > 127i32) {
                            break 'l_L11_f;
                        }
                        crate::system::get_byte(&mut self.tfm_file);
                        nk = ((nk).wrapping_mul(256i32)).wrapping_add(self.tfm_file.buf);
                    }
                    crate::system::get_byte(&mut self.tfm_file);
                    {
                        ne = self.tfm_file.buf;
                        if (ne > 127i32) {
                            break 'l_L11_f;
                        }
                        crate::system::get_byte(&mut self.tfm_file);
                        ne = ((ne).wrapping_mul(256i32)).wrapping_add(self.tfm_file.buf);
                    }
                    crate::system::get_byte(&mut self.tfm_file);
                    {
                        np = self.tfm_file.buf;
                        if (np > 127i32) {
                            break 'l_L11_f;
                        }
                        crate::system::get_byte(&mut self.tfm_file);
                        np = ((np).wrapping_mul(256i32)).wrapping_add(self.tfm_file.buf);
                    }
                    if (lf
                        != ((((((((((6i32).wrapping_add(lh))
                            .wrapping_add(((ec).wrapping_sub(bc)).wrapping_add(1i32)))
                        .wrapping_add(nw))
                        .wrapping_add(nh))
                        .wrapping_add(nd))
                        .wrapping_add(ni))
                        .wrapping_add(nl))
                        .wrapping_add(nk))
                        .wrapping_add(ne))
                        .wrapping_add(np))
                    {
                        break 'l_L11_f;
                    }
                    if ((((nw == 0i32) || (nh == 0i32)) || (nd == 0i32)) || (ni == 0i32)) {
                        break 'l_L11_f;
                    }
                }
                // §593
                lf = ((lf).wrapping_sub(6i32)).wrapping_sub(lh);
                if (np < 7i32) {
                    lf = ((lf).wrapping_add(7i32)).wrapping_sub(np);
                }
                if ((self.font_ptr == font_max)
                    || ((self.fmem_ptr).wrapping_add(lf) > font_mem_size))
                {
                    // §594
                    {
                        {
                            self.dg_mark();
                            if (self.interaction == error_stop_mode) {}
                            if self.file_line_error_style_p {
                                self.print_file_line();
                            } else {
                                self.print_nl(264i32);
                            }
                            self.print(970i32);
                        }
                        self.sprint_cs(u);
                        self.print_char(61i32);
                        self.print_file_name(nom, aire, 345i32);
                        if (s >= 0i32) {
                            {
                                self.print(906i32);
                                self.print_scaled(s);
                                self.print(312i32);
                            }
                        } else {
                            if (s != (1000i32).wrapping_neg()) {
                                {
                                    self.print(971i32);
                                    self.print_int((((s).wrapping_neg()) as i64));
                                }
                            }
                        }
                        self.print(980i32);
                        {
                            self.help_ptr = 4i32;
                            self.help_line[crate::ix::U((3i32) as usize)] = 981i32;
                            self.help_line[crate::ix::U((2i32) as usize)] = 982i32;
                            self.help_line[crate::ix::U((1i32) as usize)] = 983i32;
                            self.help_line[crate::ix::U((0i32) as usize)] = 984i32;
                        }
                        self.error();
                        break 'l_done_f;
                    }
                }
                // §593
                f = (self.font_ptr).wrapping_add(1i32);
                {
                    let __v477 = (self.fmem_ptr).wrapping_sub(bc);
                    self.char_base[crate::ix::U((f) as usize)] = __v477;
                }
                {
                    let __v478 = ((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))
                        .wrapping_add(ec))
                    .wrapping_add(1i32);
                    self.width_base[crate::ix::U((f) as usize)] = __v478;
                }
                {
                    let __v479 =
                        (*self.width_base.at::<9001>(crate::ix::U((f) as usize))).wrapping_add(nw);
                    self.height_base[crate::ix::U((f) as usize)] = __v479;
                }
                {
                    let __v480 =
                        (*self.height_base.at::<9001>(crate::ix::U((f) as usize))).wrapping_add(nh);
                    self.depth_base[crate::ix::U((f) as usize)] = __v480;
                }
                {
                    let __v481 =
                        (*self.depth_base.at::<9001>(crate::ix::U((f) as usize))).wrapping_add(nd);
                    self.italic_base[crate::ix::U((f) as usize)] = __v481;
                }
                {
                    let __v482 =
                        (*self.italic_base.at::<9001>(crate::ix::U((f) as usize))).wrapping_add(ni);
                    self.lig_kern_base[crate::ix::U((f) as usize)] = __v482;
                }
                {
                    let __v483 = ((*self.lig_kern_base.at::<9001>(crate::ix::U((f) as usize)))
                        .wrapping_add(nl))
                    .wrapping_sub((256i32).wrapping_mul(128i32));
                    self.kern_base[crate::ix::U((f) as usize)] = __v483;
                }
                {
                    let __v484 = ((*self.kern_base.at::<9001>(crate::ix::U((f) as usize)))
                        .wrapping_add((256i32).wrapping_mul(128i32)))
                    .wrapping_add(nk);
                    self.exten_base[crate::ix::U((f) as usize)] = __v484;
                }
                {
                    let __v485 =
                        (*self.exten_base.at::<9001>(crate::ix::U((f) as usize))).wrapping_add(ne);
                    self.param_base[crate::ix::U((f) as usize)] = __v485;
                }
                // §595
                {
                    if (lh < 2i32) {
                        break 'l_L11_f;
                    }
                    {
                        crate::system::get_byte(&mut self.tfm_file);
                        a = self.tfm_file.buf;
                        qw.set_b0(a);
                        crate::system::get_byte(&mut self.tfm_file);
                        b = self.tfm_file.buf;
                        qw.set_b1(b);
                        crate::system::get_byte(&mut self.tfm_file);
                        c = self.tfm_file.buf;
                        qw.set_b2(c);
                        crate::system::get_byte(&mut self.tfm_file);
                        d = self.tfm_file.buf;
                        qw.set_b3(d);
                        self.font_check[crate::ix::U((f) as usize)] = qw;
                    }
                    crate::system::get_byte(&mut self.tfm_file);
                    {
                        z = self.tfm_file.buf;
                        if (z > 127i32) {
                            break 'l_L11_f;
                        }
                        crate::system::get_byte(&mut self.tfm_file);
                        z = ((z).wrapping_mul(256i32)).wrapping_add(self.tfm_file.buf);
                    }
                    crate::system::get_byte(&mut self.tfm_file);
                    z = ((z).wrapping_mul(256i32)).wrapping_add(self.tfm_file.buf);
                    crate::system::get_byte(&mut self.tfm_file);
                    z = ((z).wrapping_mul(16i32)).wrapping_add((self.tfm_file.buf / 16i32));
                    if (z < unity) {
                        break 'l_L11_f;
                    }
                    while (lh > 2i32) {
                        {
                            crate::system::get_byte(&mut self.tfm_file);
                            crate::system::get_byte(&mut self.tfm_file);
                            crate::system::get_byte(&mut self.tfm_file);
                            crate::system::get_byte(&mut self.tfm_file);
                            lh = (lh).wrapping_sub(1i32);
                        }
                    }
                    self.font_dsize[crate::ix::U((f) as usize)] = z;
                    if (s != (1000i32).wrapping_neg()) {
                        if (s >= 0i32) {
                            z = s;
                        } else {
                            {
                                self.save_arith_error = self.arith_error;
                                sw = z;
                                z = self.xn_over_d(z, (s).wrapping_neg(), 1000i32);
                                if (self.arith_error || (z >= 134217728i32)) {
                                    {
                                        {
                                            self.dg_mark();
                                            if (self.interaction == error_stop_mode) {}
                                            if self.file_line_error_style_p {
                                                self.print_file_line();
                                            } else {
                                                self.print_nl(264i32);
                                            }
                                            self.print(970i32);
                                        }
                                        self.sprint_cs(u);
                                        self.print_char(61i32);
                                        self.print_file_name(nom, aire, 345i32);
                                        if (s >= 0i32) {
                                            {
                                                self.print(906i32);
                                                self.print_scaled(s);
                                                self.print(312i32);
                                            }
                                        } else {
                                            if (s != (1000i32).wrapping_neg()) {
                                                {
                                                    self.print(971i32);
                                                    self.print_int((((s).wrapping_neg()) as i64));
                                                }
                                            }
                                        }
                                        self.print(985i32);
                                        {
                                            self.help_ptr = 1i32;
                                            self.help_line[crate::ix::U((0i32) as usize)] = 986i32;
                                        }
                                        self.error();
                                        z = sw;
                                    }
                                }
                                self.arith_error = self.save_arith_error;
                            }
                        }
                    }
                    self.font_size[crate::ix::U((f) as usize)] = z;
                }
                // §596
                {
                    let __for_end_4 = (*self.width_base.at::<9001>(crate::ix::U((f) as usize)))
                        .wrapping_sub(1i32);
                    k = self.fmem_ptr;
                    while k <= __for_end_4 {
                        {
                            {
                                crate::system::get_byte(&mut self.tfm_file);
                                a = self.tfm_file.buf;
                                qw.set_b0(a);
                                crate::system::get_byte(&mut self.tfm_file);
                                b = self.tfm_file.buf;
                                qw.set_b1(b);
                                crate::system::get_byte(&mut self.tfm_file);
                                c = self.tfm_file.buf;
                                qw.set_b2(c);
                                crate::system::get_byte(&mut self.tfm_file);
                                d = self.tfm_file.buf;
                                qw.set_b3(d);
                                self.font_info[crate::ix::U((k) as usize)].set_qqqq(qw);
                            }
                            if ((((a >= nw) || ((b / 16i32) >= nh)) || ((b % 16i32) >= nd))
                                || ((c / 4i32) >= ni))
                            {
                                break 'l_L11_f;
                            }
                            match (c % 4i32) {
                                lig_tag => {
                                    if (d >= nl) {
                                        break 'l_L11_f;
                                    }
                                }
                                ext_tag => {
                                    if (d >= ne) {
                                        break 'l_L11_f;
                                    }
                                }
                                list_tag => {
                                    // §597
                                    {
                                        'l_not_found_f: {
                                            {
                                                if ((d < bc) || (d > ec)) {
                                                    break 'l_L11_f;
                                                }
                                            }
                                            while (d
                                                < ((k).wrapping_add(bc))
                                                    .wrapping_sub(self.fmem_ptr))
                                            {
                                                {
                                                    qw = (*self.font_info.at::<8000001>(
                                                        crate::ix::U(
                                                            ((*self.char_base.at::<9001>(
                                                                crate::ix::U((f) as usize),
                                                            ))
                                                            .wrapping_add(d))
                                                                as usize,
                                                        ),
                                                    ))
                                                    .qqqq();
                                                    if ((qw.b2() % 4i32) != list_tag) {
                                                        break 'l_not_found_f;
                                                    }
                                                    d = qw.b3();
                                                }
                                            }
                                            if (d
                                                == ((k).wrapping_add(bc))
                                                    .wrapping_sub(self.fmem_ptr))
                                            {
                                                break 'l_L11_f;
                                            }
                                        }
                                    }
                                }
                                _ => {
                                    // §596
                                }
                            }
                        }
                        k = k.wrapping_add(1);
                    }
                }
                // §599
                {
                    // §600
                    {
                        alpha = 16i32;
                        if (z >= 134217728i32) {
                            self.pdf_error(604i32, 987i32);
                        }
                        while (z >= 8388608i32) {
                            {
                                z = (z / 2i32);
                                alpha = (alpha).wrapping_add(alpha);
                            }
                        }
                        beta = (256i32).total_div(alpha);
                        alpha = (alpha).wrapping_mul(z);
                    }
                    // §599
                    {
                        let __for_end_5 =
                            (*self.lig_kern_base.at::<9001>(crate::ix::U((f) as usize)))
                                .wrapping_sub(1i32);
                        k = (*self.width_base.at::<9001>(crate::ix::U((f) as usize)));
                        while k <= __for_end_5 {
                            {
                                crate::system::get_byte(&mut self.tfm_file);
                                a = self.tfm_file.buf;
                                crate::system::get_byte(&mut self.tfm_file);
                                b = self.tfm_file.buf;
                                crate::system::get_byte(&mut self.tfm_file);
                                c = self.tfm_file.buf;
                                crate::system::get_byte(&mut self.tfm_file);
                                d = self.tfm_file.buf;
                                sw = ((((d).wrapping_mul(z) / 256i32)
                                    .wrapping_add((c).wrapping_mul(z))
                                    / 256i32)
                                    .wrapping_add((b).wrapping_mul(z)))
                                .total_div(beta);
                                if (a == 0i32) {
                                    self.font_info[crate::ix::U((k) as usize)].set_int(sw);
                                } else {
                                    if (a == 255i32) {
                                        self.font_info[crate::ix::U((k) as usize)]
                                            .set_int((sw).wrapping_sub(alpha));
                                    } else {
                                        break 'l_L11_f;
                                    }
                                }
                            }
                            k = k.wrapping_add(1);
                        }
                    }
                    if ((*self.font_info.at::<8000001>(crate::ix::U(
                        (*self.width_base.at::<9001>(crate::ix::U((f) as usize))) as usize,
                    )))
                    .int()
                        != 0i32)
                    {
                        break 'l_L11_f;
                    }
                    if ((*self.font_info.at::<8000001>(crate::ix::U(
                        (*self.height_base.at::<9001>(crate::ix::U((f) as usize))) as usize,
                    )))
                    .int()
                        != 0i32)
                    {
                        break 'l_L11_f;
                    }
                    if ((*self.font_info.at::<8000001>(crate::ix::U(
                        (*self.depth_base.at::<9001>(crate::ix::U((f) as usize))) as usize,
                    )))
                    .int()
                        != 0i32)
                    {
                        break 'l_L11_f;
                    }
                    if ((*self.font_info.at::<8000001>(crate::ix::U(
                        (*self.italic_base.at::<9001>(crate::ix::U((f) as usize))) as usize,
                    )))
                    .int()
                        != 0i32)
                    {
                        break 'l_L11_f;
                    }
                }
                // §601
                bch_label = 32767i32;
                bchar = 256i32;
                if (nl > 0i32) {
                    {
                        {
                            let __for_end_6 =
                                ((*self.kern_base.at::<9001>(crate::ix::U((f) as usize)))
                                    .wrapping_add((256i32).wrapping_mul(128i32)))
                                .wrapping_sub(1i32);
                            k = (*self.lig_kern_base.at::<9001>(crate::ix::U((f) as usize)));
                            while k <= __for_end_6 {
                                {
                                    {
                                        crate::system::get_byte(&mut self.tfm_file);
                                        a = self.tfm_file.buf;
                                        qw.set_b0(a);
                                        crate::system::get_byte(&mut self.tfm_file);
                                        b = self.tfm_file.buf;
                                        qw.set_b1(b);
                                        crate::system::get_byte(&mut self.tfm_file);
                                        c = self.tfm_file.buf;
                                        qw.set_b2(c);
                                        crate::system::get_byte(&mut self.tfm_file);
                                        d = self.tfm_file.buf;
                                        qw.set_b3(d);
                                        self.font_info[crate::ix::U((k) as usize)].set_qqqq(qw);
                                    }
                                    if (a > 128i32) {
                                        {
                                            if (((256i32).wrapping_mul(c)).wrapping_add(d) >= nl) {
                                                break 'l_L11_f;
                                            }
                                            if (a == 255i32) {
                                                if (k
                                                    == (*self
                                                        .lig_kern_base
                                                        .at::<9001>(crate::ix::U((f) as usize))))
                                                {
                                                    bchar = b;
                                                }
                                            }
                                        }
                                    } else {
                                        {
                                            if (b != bchar) {
                                                {
                                                    {
                                                        if ((b < bc) || (b > ec)) {
                                                            break 'l_L11_f;
                                                        }
                                                    }
                                                    qw = (*self.font_info.at::<8000001>(
                                                        crate::ix::U(
                                                            ((*self.char_base.at::<9001>(
                                                                crate::ix::U((f) as usize),
                                                            ))
                                                            .wrapping_add(b))
                                                                as usize,
                                                        ),
                                                    ))
                                                    .qqqq();
                                                    if (!(qw.b0() > min_quarterword)) {
                                                        break 'l_L11_f;
                                                    }
                                                }
                                            }
                                            if (c < 128i32) {
                                                {
                                                    {
                                                        if ((d < bc) || (d > ec)) {
                                                            break 'l_L11_f;
                                                        }
                                                    }
                                                    qw = (*self.font_info.at::<8000001>(
                                                        crate::ix::U(
                                                            ((*self.char_base.at::<9001>(
                                                                crate::ix::U((f) as usize),
                                                            ))
                                                            .wrapping_add(d))
                                                                as usize,
                                                        ),
                                                    ))
                                                    .qqqq();
                                                    if (!(qw.b0() > min_quarterword)) {
                                                        break 'l_L11_f;
                                                    }
                                                }
                                            } else {
                                                if (((256i32)
                                                    .wrapping_mul((c).wrapping_sub(128i32)))
                                                .wrapping_add(d)
                                                    >= nk)
                                                {
                                                    break 'l_L11_f;
                                                }
                                            }
                                            if (a < 128i32) {
                                                if ((((k).wrapping_sub(
                                                    (*self
                                                        .lig_kern_base
                                                        .at::<9001>(crate::ix::U((f) as usize))),
                                                ))
                                                .wrapping_add(a))
                                                .wrapping_add(1i32)
                                                    >= nl)
                                                {
                                                    break 'l_L11_f;
                                                }
                                            }
                                        }
                                    }
                                }
                                k = k.wrapping_add(1);
                            }
                        }
                        if (a == 255i32) {
                            bch_label = ((256i32).wrapping_mul(c)).wrapping_add(d);
                        }
                    }
                }
                {
                    let __for_end_4 = (*self.exten_base.at::<9001>(crate::ix::U((f) as usize)))
                        .wrapping_sub(1i32);
                    k = (*self.kern_base.at::<9001>(crate::ix::U((f) as usize)))
                        .wrapping_add((256i32).wrapping_mul(128i32));
                    while k <= __for_end_4 {
                        {
                            crate::system::get_byte(&mut self.tfm_file);
                            a = self.tfm_file.buf;
                            crate::system::get_byte(&mut self.tfm_file);
                            b = self.tfm_file.buf;
                            crate::system::get_byte(&mut self.tfm_file);
                            c = self.tfm_file.buf;
                            crate::system::get_byte(&mut self.tfm_file);
                            d = self.tfm_file.buf;
                            sw = ((((d).wrapping_mul(z) / 256i32)
                                .wrapping_add((c).wrapping_mul(z))
                                / 256i32)
                                .wrapping_add((b).wrapping_mul(z)))
                            .total_div(beta);
                            if (a == 0i32) {
                                self.font_info[crate::ix::U((k) as usize)].set_int(sw);
                            } else {
                                if (a == 255i32) {
                                    self.font_info[crate::ix::U((k) as usize)]
                                        .set_int((sw).wrapping_sub(alpha));
                                } else {
                                    break 'l_L11_f;
                                }
                            }
                        }
                        k = k.wrapping_add(1);
                    }
                }
                // §602
                {
                    let __for_end_4 = (*self.param_base.at::<9001>(crate::ix::U((f) as usize)))
                        .wrapping_sub(1i32);
                    k = (*self.exten_base.at::<9001>(crate::ix::U((f) as usize)));
                    while k <= __for_end_4 {
                        {
                            {
                                crate::system::get_byte(&mut self.tfm_file);
                                a = self.tfm_file.buf;
                                qw.set_b0(a);
                                crate::system::get_byte(&mut self.tfm_file);
                                b = self.tfm_file.buf;
                                qw.set_b1(b);
                                crate::system::get_byte(&mut self.tfm_file);
                                c = self.tfm_file.buf;
                                qw.set_b2(c);
                                crate::system::get_byte(&mut self.tfm_file);
                                d = self.tfm_file.buf;
                                qw.set_b3(d);
                                self.font_info[crate::ix::U((k) as usize)].set_qqqq(qw);
                            }
                            if (a != 0i32) {
                                {
                                    {
                                        if ((a < bc) || (a > ec)) {
                                            break 'l_L11_f;
                                        }
                                    }
                                    qw = (*self.font_info.at::<8000001>(crate::ix::U(
                                        ((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))
                                            .wrapping_add(a))
                                            as usize,
                                    )))
                                    .qqqq();
                                    if (!(qw.b0() > min_quarterword)) {
                                        break 'l_L11_f;
                                    }
                                }
                            }
                            if (b != 0i32) {
                                {
                                    {
                                        if ((b < bc) || (b > ec)) {
                                            break 'l_L11_f;
                                        }
                                    }
                                    qw = (*self.font_info.at::<8000001>(crate::ix::U(
                                        ((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))
                                            .wrapping_add(b))
                                            as usize,
                                    )))
                                    .qqqq();
                                    if (!(qw.b0() > min_quarterword)) {
                                        break 'l_L11_f;
                                    }
                                }
                            }
                            if (c != 0i32) {
                                {
                                    {
                                        if ((c < bc) || (c > ec)) {
                                            break 'l_L11_f;
                                        }
                                    }
                                    qw = (*self.font_info.at::<8000001>(crate::ix::U(
                                        ((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))
                                            .wrapping_add(c))
                                            as usize,
                                    )))
                                    .qqqq();
                                    if (!(qw.b0() > min_quarterword)) {
                                        break 'l_L11_f;
                                    }
                                }
                            }
                            {
                                {
                                    if ((d < bc) || (d > ec)) {
                                        break 'l_L11_f;
                                    }
                                }
                                qw = (*self.font_info.at::<8000001>(crate::ix::U(
                                    ((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))
                                        .wrapping_add(d))
                                        as usize,
                                )))
                                .qqqq();
                                if (!(qw.b0() > min_quarterword)) {
                                    break 'l_L11_f;
                                }
                            }
                        }
                        k = k.wrapping_add(1);
                    }
                }
                // §603
                {
                    {
                        let __for_end_5 = np;
                        k = 1i32;
                        while k <= __for_end_5 {
                            if (k == 1i32) {
                                {
                                    crate::system::get_byte(&mut self.tfm_file);
                                    sw = self.tfm_file.buf;
                                    if (sw > 127i32) {
                                        sw = (sw).wrapping_sub(256i32);
                                    }
                                    crate::system::get_byte(&mut self.tfm_file);
                                    sw =
                                        ((sw).wrapping_mul(256i32)).wrapping_add(self.tfm_file.buf);
                                    crate::system::get_byte(&mut self.tfm_file);
                                    sw =
                                        ((sw).wrapping_mul(256i32)).wrapping_add(self.tfm_file.buf);
                                    crate::system::get_byte(&mut self.tfm_file);
                                    {
                                        let __ix486 = (*self
                                            .param_base
                                            .at::<9001>(crate::ix::U((f) as usize)));
                                        let __v487 = ((sw).wrapping_mul(16i32))
                                            .wrapping_add((self.tfm_file.buf / 16i32));
                                        self.font_info[crate::ix::U((__ix486) as usize)]
                                            .set_int(__v487);
                                    }
                                }
                            } else {
                                {
                                    crate::system::get_byte(&mut self.tfm_file);
                                    a = self.tfm_file.buf;
                                    crate::system::get_byte(&mut self.tfm_file);
                                    b = self.tfm_file.buf;
                                    crate::system::get_byte(&mut self.tfm_file);
                                    c = self.tfm_file.buf;
                                    crate::system::get_byte(&mut self.tfm_file);
                                    d = self.tfm_file.buf;
                                    sw = ((((d).wrapping_mul(z) / 256i32)
                                        .wrapping_add((c).wrapping_mul(z))
                                        / 256i32)
                                        .wrapping_add((b).wrapping_mul(z)))
                                    .total_div(beta);
                                    if (a == 0i32) {
                                        {
                                            let __ix488 = ((*self
                                                .param_base
                                                .at::<9001>(crate::ix::U((f) as usize)))
                                            .wrapping_add(k))
                                            .wrapping_sub(1i32);
                                            self.font_info[crate::ix::U((__ix488) as usize)]
                                                .set_int(sw);
                                        }
                                    } else {
                                        if (a == 255i32) {
                                            {
                                                let __ix489 = ((*self
                                                    .param_base
                                                    .at::<9001>(crate::ix::U((f) as usize)))
                                                .wrapping_add(k))
                                                .wrapping_sub(1i32);
                                                self.font_info[crate::ix::U((__ix489) as usize)]
                                                    .set_int((sw).wrapping_sub(alpha));
                                            }
                                        } else {
                                            break 'l_L11_f;
                                        }
                                    }
                                }
                            }
                            k = k.wrapping_add(1);
                        }
                    }
                    if crate::system::eof(&self.tfm_file) {
                        break 'l_L11_f;
                    }
                    {
                        let __for_end_5 = 7i32;
                        k = (np).wrapping_add(1i32);
                        while k <= __for_end_5 {
                            {
                                let __ix490 =
                                    ((*self.param_base.at::<9001>(crate::ix::U((f) as usize)))
                                        .wrapping_add(k))
                                    .wrapping_sub(1i32);
                                self.font_info[crate::ix::U((__ix490) as usize)].set_int(0i32);
                            }
                            k = k.wrapping_add(1);
                        }
                    }
                }
                // §604
                if (np >= 7i32) {
                    self.font_params[crate::ix::U((f) as usize)] = np;
                } else {
                    self.font_params[crate::ix::U((f) as usize)] = 7i32;
                }
                {
                    let __v491 = __av_eqtb[crate::ix::U(((29323i32) - 1) as usize)].int();
                    self.hyphen_char[crate::ix::U((f) as usize)] = __v491;
                }
                {
                    let __v492 = __av_eqtb[crate::ix::U(((29324i32) - 1) as usize)].int();
                    self.skew_char[crate::ix::U((f) as usize)] = __v492;
                }
                if (bch_label < nl) {
                    {
                        let __v493 = (bch_label).wrapping_add(
                            (*self.lig_kern_base.at::<9001>(crate::ix::U((f) as usize))),
                        );
                        self.bchar_label[crate::ix::U((f) as usize)] = __v493;
                    }
                } else {
                    self.bchar_label[crate::ix::U((f) as usize)] = non_address;
                }
                self.font_bchar[crate::ix::U((f) as usize)] = bchar;
                self.font_false_bchar[crate::ix::U((f) as usize)] = bchar;
                if (bchar <= ec) {
                    if (bchar >= bc) {
                        {
                            qw = (*self.font_info.at::<8000001>(crate::ix::U(
                                ((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))
                                    .wrapping_add(bchar)) as usize,
                            )))
                            .qqqq();
                            if (qw.b0() > min_quarterword) {
                                self.font_false_bchar[crate::ix::U((f) as usize)] = non_char;
                            }
                        }
                    }
                }
                self.font_name[crate::ix::U((f) as usize)] = nom;
                self.font_area[crate::ix::U((f) as usize)] = aire;
                self.font_bc[crate::ix::U((f) as usize)] = bc;
                self.font_ec[crate::ix::U((f) as usize)] = ec;
                self.font_glue[crate::ix::U((f) as usize)] = null;
                {
                    let __v494 = (*self.char_base.at::<9001>(crate::ix::U((f) as usize)));
                    self.char_base[crate::ix::U((f) as usize)] = __v494;
                }
                {
                    let __v495 = (*self.width_base.at::<9001>(crate::ix::U((f) as usize)));
                    self.width_base[crate::ix::U((f) as usize)] = __v495;
                }
                {
                    let __v496 = (*self.lig_kern_base.at::<9001>(crate::ix::U((f) as usize)));
                    self.lig_kern_base[crate::ix::U((f) as usize)] = __v496;
                }
                {
                    let __v497 = (*self.kern_base.at::<9001>(crate::ix::U((f) as usize)));
                    self.kern_base[crate::ix::U((f) as usize)] = __v497;
                }
                {
                    let __v498 = (*self.exten_base.at::<9001>(crate::ix::U((f) as usize)));
                    self.exten_base[crate::ix::U((f) as usize)] = __v498;
                }
                {
                    let __v499 = (*self.param_base.at::<9001>(crate::ix::U((f) as usize)))
                        .wrapping_sub(1i32);
                    self.param_base[crate::ix::U((f) as usize)] = __v499;
                }
                self.fmem_ptr = (self.fmem_ptr).wrapping_add(lf);
                self.font_ptr = f;
                g = f;
                break 'l_done_f;
            }
            // §587
            {
                // §588
                self.dg_mark();
                if (self.interaction == error_stop_mode) {}
                if self.file_line_error_style_p {
                    self.print_file_line();
                } else {
                    self.print_nl(264i32);
                }
                self.print(970i32);
            }
            self.sprint_cs(u);
            self.print_char(61i32);
            self.print_file_name(nom, aire, 345i32);
            if (s >= 0i32) {
                {
                    self.print(906i32);
                    self.print_scaled(s);
                    self.print(312i32);
                }
            } else {
                if (s != (1000i32).wrapping_neg()) {
                    {
                        self.print(971i32);
                        self.print_int((((s).wrapping_neg()) as i64));
                    }
                }
            }
            if file_opened {
                self.print(972i32);
            } else {
                if name_too_long {
                    self.print(973i32);
                } else {
                    self.print(974i32);
                }
            }
            {
                self.help_ptr = 5i32;
                self.help_line[crate::ix::U((4i32) as usize)] = 975i32;
                self.help_line[crate::ix::U((3i32) as usize)] = 976i32;
                self.help_line[crate::ix::U((2i32) as usize)] = 977i32;
                self.help_line[crate::ix::U((1i32) as usize)] = 978i32;
                self.help_line[crate::ix::U((0i32) as usize)] = 979i32;
            }
            self.error();
        }
        // §587
        if file_opened {
            {
                let mut __f0 = ::core::mem::take(&mut self.tfm_file);
                let __r = self.b_close(&mut __f0);
                self.tfm_file = __f0;
                __r
            };
        }
        if self.bm_on {
            if (g != null_font) {
                self.flashtex_bm_font_new(
                    g,
                    (*self.char_base.at::<9001>(crate::ix::U((g) as usize)))
                        .wrapping_add((*self.font_bc.at::<9001>(crate::ix::U((g) as usize)))),
                );
            }
        }
        read_font_info = g;
        read_font_info
    }

    /// A `fix_word` whose four bytes are $(a,b,c,d)$ from left to right represents
    /// the number
    /// $$x=\left\{\vcenter{\halign{$#$,\hfil\qquad&if $#$\hfil\cr
    /// b\cdot2^{-4}+c\cdot2^{-12}+d\cdot2^{-20}&a=0;\cr
    /// -16+b\cdot2^{-4}+c\cdot2^{-12}+d\cdot2^{-20}&a=255.\cr}}\right.$$
    /// (No other choices of `a` are allowed, since the magnitude of a number in
    /// design-size units must be less than 16.)  We want to multiply this
    /// quantity by the integer~`z`, which is known to be less than $2^{27}$.
    /// If $`z`<2^{23}$, the individual multiplications $b\cdot z$,
    /// $c\cdot z$, $d\cdot z$ cannot overflow; otherwise we will divide `z` by 2,
    /// 4, 8, or 16, to obtain a multiplier less than $2^{23}$, and we can
    /// compensate for this later. If `z` has thereby been replaced by
    /// $`z`^\prime=`z`/2^e$, let $\beta=2^{4-e}$; we shall compute
    /// $$\lfloor(b+c\cdot2^{-8}+d\cdot2^{-16})\,z^\prime/\beta\rfloor$$
    /// ...
    // §598
    pub fn store_scaled_f(&mut self, mut sq: scaled, mut z: scaled) -> scaled {
        let mut store_scaled_f: scaled = 0;
        let mut a: eight_bits = 0; // §598
        let mut b: eight_bits = 0; // §598
        let mut c: eight_bits = 0; // §598
        let mut d: eight_bits = 0; // §598
        let mut sw: scaled = 0; // §598
        let mut alpha: i32 = 0; // §598
        let mut beta: i32 = 0; // §598
        alpha = 16i32;
        if (z >= 134217728i32) {
            self.pdf_error(604i32, 987i32);
        }
        while (z >= 8388608i32) {
            {
                z = (z / 2i32);
                alpha = (alpha).wrapping_add(alpha);
            }
        }
        beta = (256i32).total_div(alpha);
        alpha = (alpha).wrapping_mul(z);
        if (sq >= 0i32) {
            {
                d = (sq % 256i32);
                sq = (sq / 256i32);
                c = (sq % 256i32);
                sq = (sq / 256i32);
                b = (sq % 256i32);
                sq = (sq / 256i32);
                a = (sq % 256i32);
            }
        } else {
            {
                sq = ((sq).wrapping_add(1073741824i32)).wrapping_add(1073741824i32);
                d = (sq % 256i32);
                sq = (sq / 256i32);
                c = (sq % 256i32);
                sq = (sq / 256i32);
                b = (sq % 256i32);
                sq = (sq / 256i32);
                a = ((sq).wrapping_add(128i32) % 256i32);
            }
        }
        sw = ((((d).wrapping_mul(z) / 256i32).wrapping_add((c).wrapping_mul(z)) / 256i32)
            .wrapping_add((b).wrapping_mul(z)))
        .total_div(beta);
        if (a == 0i32) {
            store_scaled_f = sw;
        } else {
            if (a == 255i32) {
                store_scaled_f = (sw).wrapping_sub(alpha);
            } else {
                self.pdf_error(988i32, 989i32);
            }
        }
        store_scaled_f
    }

    /// When \TeX\ wants to typeset a character that doesn't exist, the
    /// character node is not created; thus the output routine can assume
    /// that characters exist when it sees them. The following procedure
    /// prints a warning message unless the user has suppressed it.
    // §609
    pub fn char_warning(&mut self, mut f: internal_font_number, mut c: eight_bits) {
        let mut old_setting: i32 = 0; // §609
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        if (__av_eqtb[crate::ix::U(((29312i32) - 1) as usize)].int() > 0i32) {
            {
                old_setting = __av_eqtb[crate::ix::U(((29306i32) - 1) as usize)].int();
                if ((self.eTeX_mode == 1i32)
                    && (__av_eqtb[crate::ix::U(((29312i32) - 1) as usize)].int() > 1i32))
                {
                    __av_eqtb[crate::ix::U(((29306i32) - 1) as usize)].set_int(1i32);
                }
                if (__av_eqtb[crate::ix::U(((29312i32) - 1) as usize)].int() > 2i32) {
                    {
                        self.dg_mark();
                        if (self.interaction == error_stop_mode) {}
                        if self.file_line_error_style_p {
                            self.print_file_line();
                        } else {
                            self.print_nl(264i32);
                        }
                        self.print(998i32);
                    }
                } else {
                    {
                        self.begin_diagnostic();
                        self.print_nl(998i32);
                    }
                }
                self.print(c);
                if (__av_eqtb[crate::ix::U(((29312i32) - 1) as usize)].int() > 2i32) {
                    {
                        self.print(286i32);
                        self.print_hex(c);
                        self.print(41i32);
                    }
                }
                self.print(999i32);
                self.slow_print((*self.font_name.at::<9001>(crate::ix::U((f) as usize))));
                if (__av_eqtb[crate::ix::U(((29312i32) - 1) as usize)].int() < 3i32) {
                    self.print_char(33i32);
                }
                __av_eqtb[crate::ix::U(((29306i32) - 1) as usize)].set_int(old_setting);
                if (__av_eqtb[crate::ix::U(((29312i32) - 1) as usize)].int() > 2i32) {
                    {
                        self.help_ptr = 0i32;
                        self.error();
                    }
                } else {
                    self.end_diagnostic(false);
                }
            }
        }
    }

    /// Here is a function that returns a pointer to a character node for a
    /// given character in a given font. If that character doesn't exist,
    /// `null` is returned instead.
    /// This allows a character node to be used if there is an equivalent
    /// in the `char_sub_code` list.
    // §610
    pub fn new_character(&mut self, mut f: internal_font_number, mut c: eight_bits) -> halfword {
        let mut new_character: halfword = 0;
        let mut p: halfword = 0; // §610
        let mut ec: quarterword = 0; // §610
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            ec = self.effective_char(false, f, c);
            if ((*self.font_bc.at::<9001>(crate::ix::U((f) as usize))) <= ec) {
                if ((*self.font_ec.at::<9001>(crate::ix::U((f) as usize))) >= ec) {
                    if ((*self.font_info.at::<8000001>(crate::ix::U(
                        ((*self.char_base.at::<9001>(crate::ix::U((f) as usize))).wrapping_add(ec))
                            as usize,
                    )))
                    .qqqq_b0()
                        > min_quarterword)
                    {
                        {
                            p = self.get_avail();
                            __av_mem[crate::ix::U((p) as usize)].set_hh_b0(f);
                            __av_mem[crate::ix::U((p) as usize)].set_hh_b1(c);
                            new_character = p;
                            break 'l_exit_f;
                        }
                    }
                }
            }
            self.char_warning(f, c);
            new_character = null;
        }
        new_character
    }

    /// The actual output of `dvi_buf[a..b]` to `dvi_file` is performed by calling
    /// `write_dvi(a,b)`. For best results, this procedure should be optimized to
    /// run as fast as possible on each particular system, since it is part of
    /// \TeX's inner loop. It is safe to assume that `a` and `b+1` will both be
    /// multiples of 4 when `write_dvi(a,b)` is called; therefore it is possible on
    /// many machines to use efficient methods to pack four bytes per word and to
    /// output an array of words with one system call.
    // §625
    pub fn write_dvi(&mut self, mut a: dvi_index, mut b: dvi_index) {
        let mut k: dvi_index = 0; // §625
        {
            let __for_end_2 = b;
            k = a;
            while k <= __for_end_2 {
                {
                    let __w = (*self.dvi_buf.at::<16385>(crate::ix::U((k) as usize)));
                    crate::system::write_byte(&mut self.dvi_file, __w);
                }
                k = k.wrapping_add(1);
            }
        }
    }

    /// To put a byte in the buffer without paying the cost of invoking a procedure
    /// each time, we use the macro `dvi_out`.
    // §626
    pub fn dvi_swap(&mut self) {
        if (self.dvi_ptr > (2147483647i32).wrapping_sub(self.dvi_offset)) {
            {
                self.cur_s = (2i32).wrapping_neg();
                self.fatal_error(1000i32);
            }
        }
        if (self.dvi_limit == dvi_buf_size) {
            {
                self.write_dvi(0i32, (self.half_buf).wrapping_sub(1i32));
                self.dvi_limit = self.half_buf;
                self.dvi_offset = (self.dvi_offset).wrapping_add(dvi_buf_size);
                self.dvi_ptr = 0i32;
            }
        } else {
            {
                self.write_dvi(self.half_buf, (dvi_buf_size).wrapping_sub(1i32));
                self.dvi_limit = dvi_buf_size;
            }
        }
        self.dvi_gone = (self.dvi_gone).wrapping_add(self.half_buf);
    }

    /// The `dvi_four` procedure outputs four bytes in two's complement notation,
    /// without risking arithmetic overflow.
    // §628
    pub fn dvi_four(&mut self, mut x: i32) {
        if (x >= 0i32) {
            {
                self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] = (x / 16777216i32);
                self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                if (self.dvi_ptr == self.dvi_limit) {
                    self.dvi_swap();
                }
            }
        } else {
            {
                x = (x).wrapping_add(1073741824i32);
                x = (x).wrapping_add(1073741824i32);
                {
                    self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] =
                        (x / 16777216i32).wrapping_add(128i32);
                    self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                    if (self.dvi_ptr == self.dvi_limit) {
                        self.dvi_swap();
                    }
                }
            }
        }
        x = (x % 16777216i32);
        {
            self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] = (x / 65536i32);
            self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
            if (self.dvi_ptr == self.dvi_limit) {
                self.dvi_swap();
            }
        }
        x = (x % 65536i32);
        {
            self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] = (x / 256i32);
            self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
            if (self.dvi_ptr == self.dvi_limit) {
                self.dvi_swap();
            }
        }
        {
            self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] = (x % 256i32);
            self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
            if (self.dvi_ptr == self.dvi_limit) {
                self.dvi_swap();
            }
        }
    }

    /// A mild optimization of the output is performed by the `dvi_pop`
    /// routine, which issues a `pop` unless it is possible to cancel a
    /// ``push` `pop`' pair. The parameter to `dvi_pop` is the byte address
    /// following the old `push` that matches the new `pop`.
    // §629
    pub fn dvi_pop(&mut self, mut l: i32) {
        if ((l == (self.dvi_offset).wrapping_add(self.dvi_ptr)) && (self.dvi_ptr > 0i32)) {
            self.dvi_ptr = (self.dvi_ptr).wrapping_sub(1i32);
        } else {
            {
                self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] = pop;
                self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                if (self.dvi_ptr == self.dvi_limit) {
                    self.dvi_swap();
                }
            }
        }
    }

    /// Here's a procedure that outputs a font definition. Since \TeX82 uses at
    /// most 256 different fonts per job, `fnt_def1` is always used as the command code.
    // §630
    pub fn dvi_font_def(&mut self, mut f: internal_font_number) {
        let mut k: pool_pointer = 0; // §630
        if (f <= 256i32) {
            {
                {
                    self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] = fnt_def1;
                    self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                    if (self.dvi_ptr == self.dvi_limit) {
                        self.dvi_swap();
                    }
                }
                {
                    self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] = (f).wrapping_sub(1i32);
                    self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                    if (self.dvi_ptr == self.dvi_limit) {
                        self.dvi_swap();
                    }
                }
            }
        } else {
            {
                {
                    self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] = 244i32;
                    self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                    if (self.dvi_ptr == self.dvi_limit) {
                        self.dvi_swap();
                    }
                }
                {
                    self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] =
                        ((f).wrapping_sub(1i32) / 256i32);
                    self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                    if (self.dvi_ptr == self.dvi_limit) {
                        self.dvi_swap();
                    }
                }
                {
                    self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] =
                        ((f).wrapping_sub(1i32) % 256i32);
                    self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                    if (self.dvi_ptr == self.dvi_limit) {
                        self.dvi_swap();
                    }
                }
            }
        }
        {
            {
                let __ix500 = self.dvi_ptr;
                let __v501 = (*self.font_check.at::<9001>(crate::ix::U((f) as usize))).b0();
                self.dvi_buf[crate::ix::U((__ix500) as usize)] = __v501;
            }
            self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
            if (self.dvi_ptr == self.dvi_limit) {
                self.dvi_swap();
            }
        }
        {
            {
                let __ix502 = self.dvi_ptr;
                let __v503 = (*self.font_check.at::<9001>(crate::ix::U((f) as usize))).b1();
                self.dvi_buf[crate::ix::U((__ix502) as usize)] = __v503;
            }
            self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
            if (self.dvi_ptr == self.dvi_limit) {
                self.dvi_swap();
            }
        }
        {
            {
                let __ix504 = self.dvi_ptr;
                let __v505 = (*self.font_check.at::<9001>(crate::ix::U((f) as usize))).b2();
                self.dvi_buf[crate::ix::U((__ix504) as usize)] = __v505;
            }
            self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
            if (self.dvi_ptr == self.dvi_limit) {
                self.dvi_swap();
            }
        }
        {
            {
                let __ix506 = self.dvi_ptr;
                let __v507 = (*self.font_check.at::<9001>(crate::ix::U((f) as usize))).b3();
                self.dvi_buf[crate::ix::U((__ix506) as usize)] = __v507;
            }
            self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
            if (self.dvi_ptr == self.dvi_limit) {
                self.dvi_swap();
            }
        }
        self.dvi_four((*self.font_size.at::<9001>(crate::ix::U((f) as usize))));
        self.dvi_four((*self.font_dsize.at::<9001>(crate::ix::U((f) as usize))));
        {
            {
                let __ix508 = self.dvi_ptr;
                let __v509 = (*self.str_start.at::<500001>(crate::ix::U(
                    ((*self.font_area.at::<9001>(crate::ix::U((f) as usize))).wrapping_add(1i32))
                        as usize,
                )))
                .wrapping_sub(
                    (*self.str_start.at::<500001>(crate::ix::U(
                        (*self.font_area.at::<9001>(crate::ix::U((f) as usize))) as usize,
                    ))),
                );
                self.dvi_buf[crate::ix::U((__ix508) as usize)] = __v509;
            }
            self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
            if (self.dvi_ptr == self.dvi_limit) {
                self.dvi_swap();
            }
        }
        {
            {
                let __ix510 = self.dvi_ptr;
                let __v511 = (*self.str_start.at::<500001>(crate::ix::U(
                    ((*self.font_name.at::<9001>(crate::ix::U((f) as usize))).wrapping_add(1i32))
                        as usize,
                )))
                .wrapping_sub(
                    (*self.str_start.at::<500001>(crate::ix::U(
                        (*self.font_name.at::<9001>(crate::ix::U((f) as usize))) as usize,
                    ))),
                );
                self.dvi_buf[crate::ix::U((__ix510) as usize)] = __v511;
            }
            self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
            if (self.dvi_ptr == self.dvi_limit) {
                self.dvi_swap();
            }
        }
        // §631
        {
            let __for_end_2 = (*self.str_start.at::<500001>(crate::ix::U(
                ((*self.font_area.at::<9001>(crate::ix::U((f) as usize))).wrapping_add(1i32))
                    as usize,
            )))
            .wrapping_sub(1i32);
            k = (*self.str_start.at::<500001>(crate::ix::U(
                (*self.font_area.at::<9001>(crate::ix::U((f) as usize))) as usize,
            )));
            while k <= __for_end_2 {
                {
                    {
                        let __ix512 = self.dvi_ptr;
                        let __v513 = (*self.str_pool.at::<6250001>(crate::ix::U((k) as usize)));
                        self.dvi_buf[crate::ix::U((__ix512) as usize)] = __v513;
                    }
                    self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                    if (self.dvi_ptr == self.dvi_limit) {
                        self.dvi_swap();
                    }
                }
                k = k.wrapping_add(1);
            }
        }
        {
            let __for_end_2 = (*self.str_start.at::<500001>(crate::ix::U(
                ((*self.font_name.at::<9001>(crate::ix::U((f) as usize))).wrapping_add(1i32))
                    as usize,
            )))
            .wrapping_sub(1i32);
            k = (*self.str_start.at::<500001>(crate::ix::U(
                (*self.font_name.at::<9001>(crate::ix::U((f) as usize))) as usize,
            )));
            while k <= __for_end_2 {
                {
                    {
                        let __ix514 = self.dvi_ptr;
                        let __v515 = (*self.str_pool.at::<6250001>(crate::ix::U((k) as usize)));
                        self.dvi_buf[crate::ix::U((__ix514) as usize)] = __v515;
                    }
                    self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                    if (self.dvi_ptr == self.dvi_limit) {
                        self.dvi_swap();
                    }
                }
                k = k.wrapping_add(1);
            }
        }
    }

    /// Here is a subroutine that produces a \.{DVI} command for some specified
    /// downward or rightward motion. It has two parameters: `w` is the amount
    /// of motion, and `o` is either `down1` or `right1`. We use the fact that
    /// the command codes have convenient arithmetic properties: `y1-down1=w1-right1`
    /// and `z1-down1=x1-right1`.
    // §635
    pub fn movement(&mut self, mut w: scaled, mut o: eight_bits) {
        let mut mstate: small_number = 0; // §635
        let mut p: halfword = 0; // §635
        let mut q: halfword = 0; // §635
        let mut k: i32 = 0; // §635
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            'l_found_f: {
                'l_start_of_TEX_f: {
                    'l_L2_f: {
                        'l_not_found_f: {
                            q = self.get_node(movement_node_size);
                            __av_mem[crate::ix::U(((q).wrapping_add(1i32)) as usize)].set_int(w);
                            {
                                let __v516 = (self.dvi_offset).wrapping_add(self.dvi_ptr);
                                __av_mem[crate::ix::U(((q).wrapping_add(2i32)) as usize)]
                                    .set_int(__v516);
                            }
                            if (o == down1) {
                                {
                                    {
                                        let __v517 = self.down_ptr;
                                        __av_mem[crate::ix::U((q) as usize)].set_hh_rh(__v517);
                                    }
                                    self.down_ptr = q;
                                }
                            } else {
                                {
                                    {
                                        let __v518 = self.right_ptr;
                                        __av_mem[crate::ix::U((q) as usize)].set_hh_rh(__v518);
                                    }
                                    self.right_ptr = q;
                                }
                            }
                            // §639
                            p = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                            mstate = none_seen;
                            while (p != null) {
                                {
                                    if (__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)]
                                        .int()
                                        == w)
                                    {
                                        // §640
                                        match (mstate).wrapping_add(
                                            __av_mem[crate::ix::U((p) as usize)].hh_lh(),
                                        ) {
                                            3 | 4 | 15 | 16 => {
                                                if (__av_mem[crate::ix::U(
                                                    ((p).wrapping_add(2i32)) as usize,
                                                )]
                                                .int()
                                                    < self.dvi_gone)
                                                {
                                                    break 'l_not_found_f;
                                                } else {
                                                    // §641
                                                    {
                                                        k = (__av_mem[crate::ix::U(
                                                            ((p).wrapping_add(2i32)) as usize,
                                                        )]
                                                        .int())
                                                        .wrapping_sub(self.dvi_offset);
                                                        if (k < 0i32) {
                                                            k = (k).wrapping_add(dvi_buf_size);
                                                        }
                                                        {
                                                            let __v519 =
                                                                (*self.dvi_buf.at::<16385>(
                                                                    crate::ix::U((k) as usize),
                                                                ))
                                                                .wrapping_add(5i32);
                                                            self.dvi_buf
                                                                [crate::ix::U((k) as usize)] =
                                                                __v519;
                                                        }
                                                        __av_mem[crate::ix::U((p) as usize)]
                                                            .set_hh_lh(y_here);
                                                        break 'l_found_f;
                                                    }
                                                }
                                            }
                                            5 | 9 | 11 => {
                                                // §640
                                                if (__av_mem[crate::ix::U(
                                                    ((p).wrapping_add(2i32)) as usize,
                                                )]
                                                .int()
                                                    < self.dvi_gone)
                                                {
                                                    break 'l_not_found_f;
                                                } else {
                                                    // §642
                                                    {
                                                        k = (__av_mem[crate::ix::U(
                                                            ((p).wrapping_add(2i32)) as usize,
                                                        )]
                                                        .int())
                                                        .wrapping_sub(self.dvi_offset);
                                                        if (k < 0i32) {
                                                            k = (k).wrapping_add(dvi_buf_size);
                                                        }
                                                        {
                                                            let __v520 =
                                                                (*self.dvi_buf.at::<16385>(
                                                                    crate::ix::U((k) as usize),
                                                                ))
                                                                .wrapping_add(10i32);
                                                            self.dvi_buf
                                                                [crate::ix::U((k) as usize)] =
                                                                __v520;
                                                        }
                                                        __av_mem[crate::ix::U((p) as usize)]
                                                            .set_hh_lh(z_here);
                                                        break 'l_found_f;
                                                    }
                                                }
                                            }
                                            1 | 2 | 8 | 13 => {
                                                // §640
                                                break 'l_found_f;
                                            }
                                            _ => {}
                                        }
                                    } else {
                                        // §639
                                        match (mstate).wrapping_add(
                                            __av_mem[crate::ix::U((p) as usize)].hh_lh(),
                                        ) {
                                            1 => {
                                                mstate = y_seen;
                                            }
                                            2 => {
                                                mstate = z_seen;
                                            }
                                            8 | 13 => {
                                                break 'l_not_found_f;
                                            }
                                            _ => {}
                                        }
                                    }
                                    p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                                }
                            }
                        }
                        // §638
                        __av_mem[crate::ix::U((q) as usize)].set_hh_lh(yz_OK);
                        if ((((w) as i64).abs()) >= ((8388608i32) as i64)) {
                            {
                                {
                                    self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] =
                                        (o).wrapping_add(3i32);
                                    self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                                    if (self.dvi_ptr == self.dvi_limit) {
                                        self.dvi_swap();
                                    }
                                }
                                self.dvi_four(w);
                                break 'l_exit_f;
                            }
                        }
                        if ((((w) as i64).abs()) >= ((32768i32) as i64)) {
                            {
                                {
                                    self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] =
                                        (o).wrapping_add(2i32);
                                    self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                                    if (self.dvi_ptr == self.dvi_limit) {
                                        self.dvi_swap();
                                    }
                                }
                                if (w < 0i32) {
                                    w = (w).wrapping_add(16777216i32);
                                }
                                {
                                    self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] =
                                        (w / 65536i32);
                                    self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                                    if (self.dvi_ptr == self.dvi_limit) {
                                        self.dvi_swap();
                                    }
                                }
                                w = (w % 65536i32);
                                break 'l_L2_f;
                            }
                        }
                        if ((((w) as i64).abs()) >= ((128i32) as i64)) {
                            {
                                {
                                    self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] =
                                        (o).wrapping_add(1i32);
                                    self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                                    if (self.dvi_ptr == self.dvi_limit) {
                                        self.dvi_swap();
                                    }
                                }
                                if (w < 0i32) {
                                    w = (w).wrapping_add(65536i32);
                                }
                                break 'l_L2_f;
                            }
                        }
                        {
                            self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] = o;
                            self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                            if (self.dvi_ptr == self.dvi_limit) {
                                self.dvi_swap();
                            }
                        }
                        if (w < 0i32) {
                            w = (w).wrapping_add(256i32);
                        }
                        break 'l_start_of_TEX_f;
                    }
                    {
                        self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] = (w / 256i32);
                        self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                        if (self.dvi_ptr == self.dvi_limit) {
                            self.dvi_swap();
                        }
                    }
                }
                {
                    self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] = (w % 256i32);
                    self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                    if (self.dvi_ptr == self.dvi_limit) {
                        self.dvi_swap();
                    }
                }
                break 'l_exit_f;
            }
            // §635
            {
                let __v521 = __av_mem[crate::ix::U((p) as usize)].hh_lh();
                __av_mem[crate::ix::U((q) as usize)].set_hh_lh(__v521);
            }
            // §637
            if (__av_mem[crate::ix::U((q) as usize)].hh_lh() == y_here) {
                {
                    {
                        self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] =
                            (o).wrapping_add(4i32);
                        self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                        if (self.dvi_ptr == self.dvi_limit) {
                            self.dvi_swap();
                        }
                    }
                    while (__av_mem[crate::ix::U((q) as usize)].hh_rh() != p) {
                        {
                            q = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                            match __av_mem[crate::ix::U((q) as usize)].hh_lh() {
                                yz_OK => {
                                    __av_mem[crate::ix::U((q) as usize)].set_hh_lh(z_OK);
                                }
                                y_OK => {
                                    __av_mem[crate::ix::U((q) as usize)].set_hh_lh(d_fixed);
                                }
                                _ => {}
                            }
                        }
                    }
                }
            } else {
                {
                    {
                        self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] =
                            (o).wrapping_add(9i32);
                        self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                        if (self.dvi_ptr == self.dvi_limit) {
                            self.dvi_swap();
                        }
                    }
                    while (__av_mem[crate::ix::U((q) as usize)].hh_rh() != p) {
                        {
                            q = __av_mem[crate::ix::U((q) as usize)].hh_rh();
                            match __av_mem[crate::ix::U((q) as usize)].hh_lh() {
                                yz_OK => {
                                    __av_mem[crate::ix::U((q) as usize)].set_hh_lh(y_OK);
                                }
                                z_OK => {
                                    __av_mem[crate::ix::U((q) as usize)].set_hh_lh(d_fixed);
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
        // §635
    }

    /// In case you are wondering when all the movement nodes are removed from
    /// \TeX's memory, the answer is that they are recycled just before
    /// `hlist_out` and `vlist_out` finish outputting a box. This restores the
    /// down and right stacks to the state they were in before the box was output,
    /// except that some `info`'s may have become more restrictive.
    // §643
    pub fn prune_movements(&mut self, mut l: i32) {
        let mut p: halfword = 0; // §643
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_exit_f: {
            'l_done_f: {
                while (self.down_ptr != null) {
                    {
                        if (__av_mem[crate::ix::U(((self.down_ptr).wrapping_add(2i32)) as usize)]
                            .int()
                            < l)
                        {
                            break 'l_done_f;
                        }
                        p = self.down_ptr;
                        self.down_ptr = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                        self.free_node(p, movement_node_size);
                    }
                }
            }
            while (self.right_ptr != null) {
                {
                    if (__av_mem[crate::ix::U(((self.right_ptr).wrapping_add(2i32)) as usize)]
                        .int()
                        < l)
                    {
                        break 'l_exit_f;
                    }
                    p = self.right_ptr;
                    self.right_ptr = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                    self.free_node(p, movement_node_size);
                }
            }
        }
    }

    /// After all this preliminary shuffling, we come finally to the routines
    /// that actually send out the requested data. Let's do \.{\\special} first
    /// (it's easier).
    /// @<Declare procedures needed in `hlist_out`, `vlist_out`
    // §1616
    pub fn special_out(&mut self, mut p: halfword) {
        let mut old_setting: i32 = 0; // §1616
        let mut k: pool_pointer = 0; // §1616
        let mut h: halfword = 0; // §1616
        let mut q: halfword = 0; // §1616
        let mut r: halfword = 0; // §1616
        let mut old_mode: i32 = 0; // §1616
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if (self.cur_h != self.dvi_h) {
            {
                self.movement((self.cur_h).wrapping_sub(self.dvi_h), right1);
                self.dvi_h = self.cur_h;
            }
        }
        if (self.cur_v != self.dvi_v) {
            {
                self.movement((self.cur_v).wrapping_sub(self.dvi_v), down1);
                self.dvi_v = self.cur_v;
            }
        }
        old_setting = self.selector;
        self.selector = new_string;
        self.spec_sout = __av_eqtb[crate::ix::U(((29341i32) - 1) as usize)].int();
        {
            let __v522 = (__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_b0())
                .wrapping_sub(64i32);
            __av_eqtb[crate::ix::U(((29341i32) - 1) as usize)].set_int(__v522);
        }
        self.mubyte_sout = __av_eqtb[crate::ix::U(((29339i32) - 1) as usize)].int();
        {
            let __v523 = (__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_b1())
                .wrapping_sub(64i32);
            __av_eqtb[crate::ix::U(((29339i32) - 1) as usize)].set_int(__v523);
        }
        self.active_noconvert = true;
        self.mubyte_slog = __av_eqtb[crate::ix::U(((29340i32) - 1) as usize)].int();
        __av_eqtb[crate::ix::U(((29340i32) - 1) as usize)].set_int(0i32);
        if ((__av_eqtb[crate::ix::U(((29339i32) - 1) as usize)].int() > 0i32)
            || (__av_eqtb[crate::ix::U(((29339i32) - 1) as usize)].int() == (1i32).wrapping_neg()))
        {
            __av_eqtb[crate::ix::U(((29340i32) - 1) as usize)].set_int(1i32);
        }
        if ((__av_eqtb[crate::ix::U(((29341i32) - 1) as usize)].int() == 2i32)
            || (__av_eqtb[crate::ix::U(((29341i32) - 1) as usize)].int() == 3i32))
        {
            {
                if ((__av_eqtb[crate::ix::U(((29339i32) - 1) as usize)].int() > 0i32)
                    || (__av_eqtb[crate::ix::U(((29339i32) - 1) as usize)].int()
                        == (1i32).wrapping_neg()))
                {
                    {
                        self.special_printing = true;
                        __av_eqtb[crate::ix::U(((29340i32) - 1) as usize)].set_int(1i32);
                    }
                }
                if (__av_eqtb[crate::ix::U(((29339i32) - 1) as usize)].int() > 1i32) {
                    self.cs_converting = true;
                }
            }
        }
        self.selector = old_setting;
        if (__av_mem[crate::ix::U((p) as usize)].hh_b1() == latespecial_node) {
            {
                // §1619
                q = self.get_avail();
                __av_mem[crate::ix::U((q) as usize)].set_hh_lh(637i32);
                r = self.get_avail();
                __av_mem[crate::ix::U((q) as usize)].set_hh_rh(r);
                __av_mem[crate::ix::U((r) as usize)].set_hh_lh(end_write_token);
                self.begin_token_list(q, inserted);
                self.begin_token_list(
                    __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(),
                    write_text,
                );
                q = self.get_avail();
                __av_mem[crate::ix::U((q) as usize)].set_hh_lh(379i32);
                self.begin_token_list(q, inserted);
                old_mode = self.cur_list.mode_field;
                self.cur_list.mode_field = 0i32;
                self.cur_cs = self.write_loc;
                q = self.scan_toks(false, true);
                self.cur_list.mode_field = old_mode;
                self.get_token();
                if (self.cur_tok != end_write_token) {
                    // §1620
                    {
                        {
                            self.dg_mark();
                            if (self.interaction == error_stop_mode) {}
                            if self.file_line_error_style_p {
                                self.print_file_line();
                            } else {
                                self.print_nl(264i32);
                            }
                            self.print(712i32);
                        }
                        {
                            self.help_ptr = 2i32;
                            self.help_line[crate::ix::U((1i32) as usize)] = 1942i32;
                            self.help_line[crate::ix::U((0i32) as usize)] = 1439i32;
                        }
                        self.error();
                        loop {
                            self.get_token();
                            if (self.cur_tok == end_write_token) {
                                break;
                            }
                        }
                    }
                }
                // §1619
                self.end_token_list();
                // §1616
                h = self.def_ref;
            }
        } else {
            h = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh();
        }
        self.selector = new_string;
        self.show_token_list(
            __av_mem[crate::ix::U((h) as usize)].hh_rh(),
            null,
            (pool_size).wrapping_sub(self.pool_ptr),
        );
        self.selector = old_setting;
        {
            if ((self.pool_ptr).wrapping_add(1i32) > pool_size) {
                self.overflow(259i32, (pool_size).wrapping_sub(self.init_pool_ptr));
            }
        }
        if ((self.pool_ptr).wrapping_sub(
            (*self
                .str_start
                .at::<500001>(crate::ix::U((self.str_ptr) as usize))),
        ) < 256i32)
        {
            {
                {
                    self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] = xxx1;
                    self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                    if (self.dvi_ptr == self.dvi_limit) {
                        self.dvi_swap();
                    }
                }
                {
                    {
                        let __ix524 = self.dvi_ptr;
                        let __v525 = (self.pool_ptr).wrapping_sub(
                            (*self
                                .str_start
                                .at::<500001>(crate::ix::U((self.str_ptr) as usize))),
                        );
                        self.dvi_buf[crate::ix::U((__ix524) as usize)] = __v525;
                    }
                    self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                    if (self.dvi_ptr == self.dvi_limit) {
                        self.dvi_swap();
                    }
                }
            }
        } else {
            {
                {
                    self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] = xxx4;
                    self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                    if (self.dvi_ptr == self.dvi_limit) {
                        self.dvi_swap();
                    }
                }
                self.dvi_four(
                    (self.pool_ptr).wrapping_sub(
                        (*self
                            .str_start
                            .at::<500001>(crate::ix::U((self.str_ptr) as usize))),
                    ),
                );
            }
        }
        if ((__av_eqtb[crate::ix::U(((29341i32) - 1) as usize)].int() == 1i32)
            || (__av_eqtb[crate::ix::U(((29341i32) - 1) as usize)].int() == 3i32))
        {
            {
                let __for_end_3 = (self.pool_ptr).wrapping_sub(1i32);
                k = (*self
                    .str_start
                    .at::<500001>(crate::ix::U((self.str_ptr) as usize)));
                while k <= __for_end_3 {
                    {
                        let __v526 = ((self.xchr[crate::ix::U(
                            (*self.str_pool.at::<6250001>(crate::ix::U((k) as usize))) as usize,
                        )]) as i32);
                        self.str_pool[crate::ix::U((k) as usize)] = __v526;
                    }
                    k = k.wrapping_add(1);
                }
            }
        }
        {
            let __for_end_2 = (self.pool_ptr).wrapping_sub(1i32);
            k = (*self
                .str_start
                .at::<500001>(crate::ix::U((self.str_ptr) as usize)));
            while k <= __for_end_2 {
                {
                    {
                        let __ix527 = self.dvi_ptr;
                        let __v528 = (*self.str_pool.at::<6250001>(crate::ix::U((k) as usize)));
                        self.dvi_buf[crate::ix::U((__ix527) as usize)] = __v528;
                    }
                    self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                    if (self.dvi_ptr == self.dvi_limit) {
                        self.dvi_swap();
                    }
                }
                k = k.wrapping_add(1);
            }
        }
        {
            let __v529 = self.spec_sout;
            __av_eqtb[crate::ix::U(((29341i32) - 1) as usize)].set_int(__v529);
        }
        {
            let __v530 = self.mubyte_sout;
            __av_eqtb[crate::ix::U(((29339i32) - 1) as usize)].set_int(__v530);
        }
        {
            let __v531 = self.mubyte_slog;
            __av_eqtb[crate::ix::U(((29340i32) - 1) as usize)].set_int(__v531);
        }
        self.special_printing = false;
        self.cs_converting = false;
        self.active_noconvert = false;
        self.pool_ptr = (*self
            .str_start
            .at::<500001>(crate::ix::U((self.str_ptr) as usize)));
        if (__av_mem[crate::ix::U((p) as usize)].hh_b1() == latespecial_node) {
            self.flush_list(self.def_ref);
        }
    }

    /// @<Declare procedures needed in `hlist_out`, `vlist_out`
    // §1618
    pub fn write_out(&mut self, mut p: halfword) {
        let mut old_setting: i32 = 0; // §1618
        let mut old_mode: i32 = 0; // §1618
        let mut j: small_number = 0; // §1618
        let mut q: halfword = 0; // §1618
        let mut r: halfword = 0; // §1618
        let mut d: i32 = 0; // §1618
        let mut clobbered: bool = false; // §1618
        let mut runsystem_ret: i32 = 0; // §1618
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        self.mubyte_sout = __av_eqtb[crate::ix::U(((29339i32) - 1) as usize)].int();
        {
            let __v532 = (__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_b1())
                .wrapping_sub(64i32);
            __av_eqtb[crate::ix::U(((29339i32) - 1) as usize)].set_int(__v532);
        }
        if (((__av_eqtb[crate::ix::U(((29339i32) - 1) as usize)].int() > 2i32)
            || (__av_eqtb[crate::ix::U(((29339i32) - 1) as usize)].int() == (1i32).wrapping_neg()))
            || (__av_eqtb[crate::ix::U(((29339i32) - 1) as usize)].int() == (2i32).wrapping_neg()))
        {
            self.write_noexpanding = true;
        }
        // §1619
        q = self.get_avail();
        __av_mem[crate::ix::U((q) as usize)].set_hh_lh(637i32);
        r = self.get_avail();
        __av_mem[crate::ix::U((q) as usize)].set_hh_rh(r);
        __av_mem[crate::ix::U((r) as usize)].set_hh_lh(end_write_token);
        self.begin_token_list(q, inserted);
        self.begin_token_list(
            __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_rh(),
            write_text,
        );
        q = self.get_avail();
        __av_mem[crate::ix::U((q) as usize)].set_hh_lh(379i32);
        self.begin_token_list(q, inserted);
        old_mode = self.cur_list.mode_field;
        self.cur_list.mode_field = 0i32;
        self.cur_cs = self.write_loc;
        q = self.scan_toks(false, true);
        self.cur_list.mode_field = old_mode;
        self.get_token();
        if (self.cur_tok != end_write_token) {
            // §1620
            {
                {
                    self.dg_mark();
                    if (self.interaction == error_stop_mode) {}
                    if self.file_line_error_style_p {
                        self.print_file_line();
                    } else {
                        self.print_nl(264i32);
                    }
                    self.print(712i32);
                }
                {
                    self.help_ptr = 2i32;
                    self.help_line[crate::ix::U((1i32) as usize)] = 1942i32;
                    self.help_line[crate::ix::U((0i32) as usize)] = 1439i32;
                }
                self.error();
                loop {
                    self.get_token();
                    if (self.cur_tok == end_write_token) {
                        break;
                    }
                }
            }
        }
        // §1619
        self.end_token_list();
        // §1618
        old_setting = self.selector;
        j = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_b0();
        if (j == 18i32) {
            self.selector = new_string;
        } else {
            if (*self.write_open.at::<18>(crate::ix::U((j) as usize))) {
                self.selector = j;
            } else {
                {
                    if ((j == 17i32) && (self.selector == term_and_log)) {
                        self.selector = log_only;
                    }
                    self.print_nl(345i32);
                }
            }
        }
        self.active_noconvert = true;
        if (__av_eqtb[crate::ix::U(((29339i32) - 1) as usize)].int() > 1i32) {
            self.cs_converting = true;
        }
        self.mubyte_slog = __av_eqtb[crate::ix::U(((29340i32) - 1) as usize)].int();
        if ((__av_eqtb[crate::ix::U(((29339i32) - 1) as usize)].int() > 0i32)
            || (__av_eqtb[crate::ix::U(((29339i32) - 1) as usize)].int() == (1i32).wrapping_neg()))
        {
            __av_eqtb[crate::ix::U(((29340i32) - 1) as usize)].set_int(1i32);
        } else {
            __av_eqtb[crate::ix::U(((29340i32) - 1) as usize)].set_int(0i32);
        }
        self.dg_write_begin(j);
        self.token_show(self.def_ref);
        self.print_ln();
        self.dg_write_end(j);
        self.cs_converting = false;
        self.write_noexpanding = false;
        self.active_noconvert = false;
        {
            let __v533 = self.mubyte_sout;
            __av_eqtb[crate::ix::U(((29339i32) - 1) as usize)].set_int(__v533);
        }
        {
            let __v534 = self.mubyte_slog;
            __av_eqtb[crate::ix::U(((29340i32) - 1) as usize)].set_int(__v534);
        }
        self.flush_list(self.def_ref);
        if (j == 18i32) {
            {
                if (__av_eqtb[crate::ix::U(((29306i32) - 1) as usize)].int() <= 0i32) {
                    self.selector = log_only;
                } else {
                    self.selector = term_and_log;
                }
                if (!self.log_opened) {
                    self.selector = term_only;
                }
                self.print_nl(1934i32);
                {
                    let __for_end_4 = ((self.pool_ptr).wrapping_sub(
                        (*self
                            .str_start
                            .at::<500001>(crate::ix::U((self.str_ptr) as usize))),
                    ))
                    .wrapping_sub(1i32);
                    d = 0i32;
                    while d <= __for_end_4 {
                        {
                            self.print(
                                (*self.str_pool.at::<6250001>(crate::ix::U(
                                    ((*self
                                        .str_start
                                        .at::<500001>(crate::ix::U((self.str_ptr) as usize)))
                                    .wrapping_add(d)) as usize,
                                ))),
                            );
                        }
                        d = d.wrapping_add(1);
                    }
                }
                self.print(1935i32);
                if self.shellenabledp {
                    {
                        {
                            if ((self.pool_ptr).wrapping_add(1i32) > pool_size) {
                                self.overflow(259i32, (pool_size).wrapping_sub(self.init_pool_ptr));
                            }
                        }
                        {
                            self.str_pool[crate::ix::U((self.pool_ptr) as usize)] = 0i32;
                            self.pool_ptr = (self.pool_ptr).wrapping_add(1i32);
                        }
                        clobbered = false;
                        {
                            let __for_end_6 = ((self.pool_ptr).wrapping_sub(
                                (*self
                                    .str_start
                                    .at::<500001>(crate::ix::U((self.str_ptr) as usize))),
                            ))
                            .wrapping_sub(1i32);
                            d = 0i32;
                            while d <= __for_end_6 {
                                {
                                    {
                                        let __ix535 = (*self
                                            .str_start
                                            .at::<500001>(crate::ix::U((self.str_ptr) as usize)))
                                        .wrapping_add(d);
                                        let __v536 = ((self.xchr[crate::ix::U(
                                            (*self.str_pool.at::<6250001>(crate::ix::U(
                                                ((*self.str_start.at::<500001>(crate::ix::U(
                                                    (self.str_ptr) as usize,
                                                )))
                                                .wrapping_add(d))
                                                    as usize,
                                            )))
                                                as usize,
                                        )])
                                            as i32);
                                        self.str_pool[crate::ix::U((__ix535) as usize)] = __v536;
                                    }
                                    if (((*self.str_pool.at::<6250001>(crate::ix::U(
                                        ((*self
                                            .str_start
                                            .at::<500001>(crate::ix::U((self.str_ptr) as usize)))
                                        .wrapping_add(d))
                                            as usize,
                                    ))) == null_code)
                                        && (d
                                            < ((self.pool_ptr).wrapping_sub(
                                                (*self.str_start.at::<500001>(crate::ix::U(
                                                    (self.str_ptr) as usize,
                                                ))),
                                            ))
                                            .wrapping_sub(1i32)))
                                    {
                                        clobbered = true;
                                    }
                                }
                                d = d.wrapping_add(1);
                            }
                        }
                        if clobbered {
                            self.print(1936i32);
                        } else {
                            {
                                runsystem_ret = self.runsystem(
                                    (*self
                                        .str_start
                                        .at::<500001>(crate::ix::U((self.str_ptr) as usize))),
                                    ((self.pool_ptr).wrapping_sub(
                                        (*self
                                            .str_start
                                            .at::<500001>(crate::ix::U((self.str_ptr) as usize))),
                                    ))
                                    .wrapping_sub(1i32),
                                );
                                if (runsystem_ret == (1i32).wrapping_neg()) {
                                    self.print(1937i32);
                                } else {
                                    if (runsystem_ret == 0i32) {
                                        self.print(1938i32);
                                    } else {
                                        if (runsystem_ret == 1i32) {
                                            self.print(1939i32);
                                        } else {
                                            if (runsystem_ret == 2i32) {
                                                self.print(1940i32);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                } else {
                    {
                        self.print(1941i32);
                    }
                }
                self.print_char(46i32);
                self.print_nl(345i32);
                self.print_ln();
                self.pool_ptr = (*self
                    .str_start
                    .at::<500001>(crate::ix::U((self.str_ptr) as usize)));
            }
        }
        self.selector = old_setting;
    }

    /// The `out_what` procedure takes care of outputting whatsit nodes for
    /// `vlist_out` and `hlist_out`\kern-.3pt.
    /// @<Declare procedures needed in `hlist_out`, `vlist_out`
    // §1621
    pub fn out_what(&mut self, mut p: halfword) {
        let mut j: small_number = 0; // §1621
        let mut old_setting: i32 = 0; // §1621
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        match __av_mem[crate::ix::U((p) as usize)].hh_b1() {
            open_node | write_node | close_node => {
                // §1623
                if (!self.doing_leaders) {
                    {
                        j = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].hh_b0();
                        if (__av_mem[crate::ix::U((p) as usize)].hh_b1() == write_node) {
                            self.write_out(p);
                        } else {
                            {
                                if (*self.write_open.at::<18>(crate::ix::U((j) as usize))) {
                                    {
                                        {
                                            let mut __f0 = ::core::mem::take(
                                                &mut self.write_file[crate::ix::U((j) as usize)],
                                            );
                                            let __r = self.a_close(&mut __f0);
                                            self.write_file[crate::ix::U((j) as usize)] = __f0;
                                            __r
                                        };
                                        {
                                            let __v537 = false;
                                            self.write_open[crate::ix::U((j) as usize)] = __v537;
                                        }
                                    }
                                }
                                if (__av_mem[crate::ix::U((p) as usize)].hh_b1() == close_node) {
                                } else {
                                    if (j < 16i32) {
                                        {
                                            self.cur_name = __av_mem
                                                [crate::ix::U(((p).wrapping_add(1i32)) as usize)]
                                            .hh_rh();
                                            self.cur_area = __av_mem
                                                [crate::ix::U(((p).wrapping_add(2i32)) as usize)]
                                            .hh_lh();
                                            self.cur_ext = __av_mem
                                                [crate::ix::U(((p).wrapping_add(2i32)) as usize)]
                                            .hh_rh();
                                            if (self.cur_ext == 345i32) {
                                                self.cur_ext = 956i32;
                                            }
                                            self.pack_file_name(
                                                self.cur_name,
                                                self.cur_area,
                                                self.cur_ext,
                                            );
                                            while ((!self.kpse_out_name_ok())
                                                || (!{
                                                    let mut __f0 = ::core::mem::take(
                                                        &mut self.write_file
                                                            [crate::ix::U((j) as usize)],
                                                    );
                                                    let __r = self.a_open_out(&mut __f0);
                                                    self.write_file[crate::ix::U((j) as usize)] =
                                                        __f0;
                                                    __r
                                                }))
                                            {
                                                self.prompt_file_name(1944i32, 956i32);
                                            }
                                            {
                                                let __v538 = true;
                                                self.write_open[crate::ix::U((j) as usize)] =
                                                    __v538;
                                            }
                                            if (self.log_opened && self.texmf_yesno_log_openout()) {
                                                {
                                                    old_setting = self.selector;
                                                    if (__av_eqtb
                                                        [crate::ix::U(((29306i32) - 1) as usize)]
                                                    .int()
                                                        <= 0i32)
                                                    {
                                                        self.selector = log_only;
                                                    } else {
                                                        self.selector = term_and_log;
                                                    }
                                                    self.print_nl(1945i32);
                                                    self.print_int(((j) as i64));
                                                    self.print(1946i32);
                                                    self.print_file_name(
                                                        self.cur_name,
                                                        self.cur_area,
                                                        self.cur_ext,
                                                    );
                                                    self.print(955i32);
                                                    self.print_nl(345i32);
                                                    self.print_ln();
                                                    self.selector = old_setting;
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
            special_node | latespecial_node => {
                // §1621
                self.special_out(p);
            }
            language_node => {}
            pdf_save_pos_node => {
                // §1622
                {
                    self.pdf_last_x_pos = (self.cur_h).wrapping_add(4736286i32);
                    self.pdf_last_y_pos =
                        ((self.cur_page_height).wrapping_sub(self.cur_v)).wrapping_sub(4736286i32);
                }
            }
            _ => {
                // §1621
                {
                    if ((pdftex_first_extension_code
                        <= __av_mem[crate::ix::U((p) as usize)].hh_b1())
                        && (__av_mem[crate::ix::U((p) as usize)].hh_b1()
                            <= pdftex_last_extension_code))
                    {
                        self.pdf_error(1875i32, 1943i32);
                    } else {
                        self.confusion(1875i32);
                    }
                }
            }
        }
    }

    // §1720
    pub fn new_edge(&mut self, mut s: small_number, mut w: scaled) -> halfword {
        let mut new_edge: halfword = 0;
        let mut p: halfword = 0; // §1720
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        p = self.get_node(edge_node_size);
        __av_mem[crate::ix::U((p) as usize)].set_hh_b0(edge_node);
        __av_mem[crate::ix::U((p) as usize)].set_hh_b1(s);
        __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].set_int(w);
        __av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].set_int(0i32);
        new_edge = p;
        new_edge
    }

    /// The `reverse` function defined here is responsible to reverse the
    /// nodes of an hlist (segment). The first parameter `this_box` is the enclosing
    /// hlist node, the second parameter `t` is to become the tail of the reversed
    /// list, and the global variable `temp_ptr` is the head of the list to be
    /// reversed. Finally `cur_g` and `cur_glue` are the current glue rounding state
    /// variables, to be updated by this function. We remove nodes from the original
    /// list and add them to the head of the new one.
    /// @<Declare procedures needed in `hlist_out`, `vlist_out`
    // §1724
    pub fn reverse(
        &mut self,
        mut this_box: halfword,
        mut t: halfword,
        cur_g: &mut scaled,
        cur_glue: &mut f64,
    ) -> halfword {
        let mut reverse: halfword = 0;
        let mut l: halfword = 0; // §1724
        let mut p: halfword = 0; // §1724
        let mut q: halfword = 0; // §1724
        let mut g_order: glue_ord = 0; // §1724
        let mut g_sign: i32 = 0; // §1724
        let mut glue_temp: f64 = 0.0; // §1724
        let mut m: halfword = 0; // §1724
        let mut n: halfword = 0; // §1724
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        'l_done_f: {
            g_order = __av_mem[crate::ix::U(((this_box).wrapping_add(5i32)) as usize)].hh_b1();
            g_sign = __av_mem[crate::ix::U(((this_box).wrapping_add(5i32)) as usize)].hh_b0();
            l = t;
            p = self.temp_ptr;
            m = min_halfword;
            n = min_halfword;
            while true {
                {
                    while (p != null) {
                        'l_reswitch_b: loop {
                            // §1725
                            if (p >= self.hi_mem_min) {
                                loop {
                                    self.f = __av_mem[crate::ix::U((p) as usize)].hh_b0();
                                    self.c = __av_mem[crate::ix::U((p) as usize)].hh_b1();
                                    self.cur_h = (self.cur_h).wrapping_add(
                                        {
                                            let __s540 = ((*self
                                                .width_base
                                                .at::<9001>(crate::ix::U((self.f) as usize)))
                                            .wrapping_add(
                                                {
                                                    let __s539 = ((*self.char_base.at::<9001>(
                                                        crate::ix::U((self.f) as usize),
                                                    ))
                                                    .wrapping_add(
                                                        self.effective_char(true, self.f, self.c),
                                                    ))
                                                        as usize;
                                                    (*self
                                                        .font_info
                                                        .at::<8000001>(crate::ix::U(__s539)))
                                                }
                                                .qqqq_b0(),
                                            ))
                                                as usize;
                                            (*self.font_info.at::<8000001>(crate::ix::U(__s540)))
                                        }
                                        .int(),
                                    );
                                    q = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                                    __av_mem[crate::ix::U((p) as usize)].set_hh_rh(l);
                                    l = p;
                                    p = q;
                                    if (!(p >= self.hi_mem_min)) {
                                        break;
                                    }
                                }
                            } else {
                                // §1726
                                {
                                    'l_L15_f: {
                                        q = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                                        match __av_mem[crate::ix::U((p) as usize)].hh_b0() {
                                            hlist_node | vlist_node | rule_node | kern_node => {
                                                self.rule_wd = __av_mem[crate::ix::U(
                                                    ((p).wrapping_add(1i32)) as usize,
                                                )]
                                                .int();
                                            }
                                            glue_node => {
                                                // §1727
                                                {
                                                    self.g = __av_mem[crate::ix::U(
                                                        ((p).wrapping_add(1i32)) as usize,
                                                    )]
                                                    .hh_lh();
                                                    self.rule_wd = (__av_mem[crate::ix::U(
                                                        ((self.g).wrapping_add(1i32)) as usize,
                                                    )]
                                                    .int())
                                                    .wrapping_sub((*cur_g));
                                                    if (g_sign != normal) {
                                                        {
                                                            if (g_sign == stretching) {
                                                                {
                                                                    if (__av_mem[crate::ix::U(
                                                                        (self.g) as usize,
                                                                    )]
                                                                    .hh_b0()
                                                                        == g_order)
                                                                    {
                                                                        {
                                                                            (*cur_glue) = ((*cur_glue) + ((__av_mem[crate::ix::U(((self.g).wrapping_add(2i32)) as usize)].int()) as f64));
                                                                            glue_temp = (__av_mem[crate::ix::U(((this_box).wrapping_add(6i32)) as usize)].gr() * (*cur_glue));
                                                                            if (glue_temp
                                                                                > 1000000000.0f64)
                                                                            {
                                                                                glue_temp =
                                                                                    1000000000.0f64;
                                                                            } else {
                                                                                if (glue_temp < (-1000000000.0f64)) {
                                                                                    glue_temp = (-1000000000.0f64);
                                                                                }
                                                                            }
                                                                            (*cur_g) = crate::system::pas_round(glue_temp);
                                                                        }
                                                                    }
                                                                }
                                                            } else {
                                                                if (__av_mem[crate::ix::U(
                                                                    (self.g) as usize,
                                                                )]
                                                                .hh_b1()
                                                                    == g_order)
                                                                {
                                                                    {
                                                                        (*cur_glue) = ((*cur_glue) - ((__av_mem[crate::ix::U(((self.g).wrapping_add(3i32)) as usize)].int()) as f64));
                                                                        glue_temp = (__av_mem
                                                                            [crate::ix::U(
                                                                                ((this_box)
                                                                                    .wrapping_add(
                                                                                        6i32,
                                                                                    ))
                                                                                    as usize,
                                                                            )]
                                                                        .gr()
                                                                            * (*cur_glue));
                                                                        if (glue_temp
                                                                            > 1000000000.0f64)
                                                                        {
                                                                            glue_temp =
                                                                                1000000000.0f64;
                                                                        } else {
                                                                            if (glue_temp < (-1000000000.0f64)) {
                                                                                glue_temp = (-1000000000.0f64);
                                                                            }
                                                                        }
                                                                        (*cur_g) = crate::system::pas_round(glue_temp);
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                    self.rule_wd =
                                                        (self.rule_wd).wrapping_add((*cur_g));
                                                    // §1700
                                                    if (((g_sign == stretching)
                                                        && (__av_mem
                                                            [crate::ix::U((self.g) as usize)]
                                                        .hh_b0()
                                                            == g_order))
                                                        || ((g_sign == shrinking)
                                                            && (__av_mem
                                                                [crate::ix::U((self.g) as usize)]
                                                            .hh_b1()
                                                                == g_order)))
                                                    {
                                                        {
                                                            {
                                                                if (__av_mem[crate::ix::U(
                                                                    (self.g) as usize,
                                                                )]
                                                                .hh_rh()
                                                                    == null)
                                                                {
                                                                    self.free_node(
                                                                        self.g,
                                                                        glue_spec_size,
                                                                    );
                                                                } else {
                                                                    {
                                                                        let __ix541 = self.g;
                                                                        let __v542 = (__av_mem
                                                                            [crate::ix::U(
                                                                                (self.g) as usize,
                                                                            )]
                                                                        .hh_rh())
                                                                        .wrapping_sub(1i32);
                                                                        __av_mem[crate::ix::U(
                                                                            (__ix541) as usize,
                                                                        )]
                                                                        .set_hh_rh(__v542);
                                                                    }
                                                                }
                                                            }
                                                            if (__av_mem
                                                                [crate::ix::U((p) as usize)]
                                                            .hh_b1()
                                                                < a_leaders)
                                                            {
                                                                {
                                                                    __av_mem[crate::ix::U(
                                                                        (p) as usize,
                                                                    )]
                                                                    .set_hh_b0(kern_node);
                                                                    {
                                                                        let __v543 = self.rule_wd;
                                                                        __av_mem[crate::ix::U(
                                                                            ((p).wrapping_add(1i32))
                                                                                as usize,
                                                                        )]
                                                                        .set_int(__v543);
                                                                    }
                                                                }
                                                            } else {
                                                                {
                                                                    self.g = self
                                                                        .get_node(glue_spec_size);
                                                                    {
                                                                        let __ix544 = self.g;
                                                                        __av_mem[crate::ix::U(
                                                                            (__ix544) as usize,
                                                                        )]
                                                                        .set_hh_b0(4i32);
                                                                    }
                                                                    {
                                                                        let __ix545 = self.g;
                                                                        __av_mem[crate::ix::U(
                                                                            (__ix545) as usize,
                                                                        )]
                                                                        .set_hh_b1(4i32);
                                                                    }
                                                                    {
                                                                        let __ix546 = (self.g)
                                                                            .wrapping_add(1i32);
                                                                        let __v547 = self.rule_wd;
                                                                        __av_mem[crate::ix::U(
                                                                            (__ix546) as usize,
                                                                        )]
                                                                        .set_int(__v547);
                                                                    }
                                                                    {
                                                                        let __ix548 = (self.g)
                                                                            .wrapping_add(2i32);
                                                                        __av_mem[crate::ix::U(
                                                                            (__ix548) as usize,
                                                                        )]
                                                                        .set_int(0i32);
                                                                    }
                                                                    {
                                                                        let __ix549 = (self.g)
                                                                            .wrapping_add(3i32);
                                                                        __av_mem[crate::ix::U(
                                                                            (__ix549) as usize,
                                                                        )]
                                                                        .set_int(0i32);
                                                                    }
                                                                    {
                                                                        let __v550 = self.g;
                                                                        __av_mem[crate::ix::U(
                                                                            ((p).wrapping_add(1i32))
                                                                                as usize,
                                                                        )]
                                                                        .set_hh_lh(__v550);
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                            ligature_node => {
                                                // §1728
                                                {
                                                    self.flush_node_list(
                                                        __av_mem[crate::ix::U(
                                                            ((p).wrapping_add(1i32)) as usize,
                                                        )]
                                                        .hh_rh(),
                                                    );
                                                    self.temp_ptr = p;
                                                    p = self.get_avail();
                                                    {
                                                        let __v551 = __av_mem[crate::ix::U(
                                                            ((self.temp_ptr).wrapping_add(1i32))
                                                                as usize,
                                                        )];
                                                        __av_mem[crate::ix::U((p) as usize)] =
                                                            __v551;
                                                    }
                                                    __av_mem[crate::ix::U((p) as usize)]
                                                        .set_hh_rh(q);
                                                    self.free_node(self.temp_ptr, small_node_size);
                                                    continue 'l_reswitch_b;
                                                }
                                            }
                                            math_node => {
                                                // §1729
                                                {
                                                    self.rule_wd = __av_mem[crate::ix::U(
                                                        ((p).wrapping_add(1i32)) as usize,
                                                    )]
                                                    .int();
                                                    if (((__av_mem[crate::ix::U((p) as usize)]
                                                        .hh_b1())
                                                        % 2)
                                                        != 0)
                                                    {
                                                        if (__av_mem
                                                            [crate::ix::U((self.LR_ptr) as usize)]
                                                        .hh_lh()
                                                            != ((L_code).wrapping_mul(
                                                                (__av_mem
                                                                    [crate::ix::U((p) as usize)]
                                                                .hh_b1()
                                                                    / L_code),
                                                            ))
                                                            .wrapping_add(3i32))
                                                        {
                                                            {
                                                                __av_mem
                                                                    [crate::ix::U((p) as usize)]
                                                                .set_hh_b0(kern_node);
                                                                self.LR_problems = (self
                                                                    .LR_problems)
                                                                    .wrapping_add(1i32);
                                                            }
                                                        } else {
                                                            {
                                                                {
                                                                    self.temp_ptr = self.LR_ptr;
                                                                    self.LR_ptr = __av_mem
                                                                        [crate::ix::U(
                                                                            (self.temp_ptr)
                                                                                as usize,
                                                                        )]
                                                                    .hh_rh();
                                                                    {
                                                                        {
                                                                            let __ix552 =
                                                                                self.temp_ptr;
                                                                            let __v553 = self.avail;
                                                                            __av_mem[crate::ix::U(
                                                                                (__ix552) as usize,
                                                                            )]
                                                                            .set_hh_rh(__v553);
                                                                        }
                                                                        self.avail = self.temp_ptr;
                                                                    }
                                                                }
                                                                if (n > min_halfword) {
                                                                    {
                                                                        n = (n).wrapping_sub(1i32);
                                                                        {
                                                                            let __v554 = (__av_mem
                                                                                [crate::ix::U(
                                                                                    (p) as usize,
                                                                                )]
                                                                            .hh_b1())
                                                                            .wrapping_sub(1i32);
                                                                            __av_mem[crate::ix::U(
                                                                                (p) as usize,
                                                                            )]
                                                                            .set_hh_b1(__v554);
                                                                        }
                                                                    }
                                                                } else {
                                                                    {
                                                                        __av_mem[crate::ix::U(
                                                                            (p) as usize,
                                                                        )]
                                                                        .set_hh_b0(kern_node);
                                                                        if (m > min_halfword) {
                                                                            m = (m)
                                                                                .wrapping_sub(1i32);
                                                                        } else {
                                                                            // §1730
                                                                            {
                                                                                self.free_node(p, medium_node_size);
                                                                                __av_mem[crate::ix::U((t) as usize)].set_hh_rh(q);
                                                                                {
                                                                                    let __v555 = self.rule_wd;
                                                                                    __av_mem[crate::ix::U(((t).wrapping_add(1i32)) as usize)].set_int(__v555);
                                                                                }
                                                                                {
                                                                                    let __v556 = ((self.cur_h).wrapping_neg()).wrapping_sub(self.rule_wd);
                                                                                    __av_mem[crate::ix::U(((t).wrapping_add(2i32)) as usize)].set_int(__v556);
                                                                                }
                                                                                break 'l_done_f;
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    } else {
                                                        // §1729
                                                        {
                                                            {
                                                                self.temp_ptr = self.get_avail();
                                                                {
                                                                    let __ix557 = self.temp_ptr;
                                                                    let __v558 = ((L_code)
                                                                        .wrapping_mul(
                                                                            (__av_mem
                                                                                [crate::ix::U(
                                                                                    (p) as usize,
                                                                                )]
                                                                            .hh_b1()
                                                                                / L_code),
                                                                        ))
                                                                    .wrapping_add(3i32);
                                                                    __av_mem[crate::ix::U(
                                                                        (__ix557) as usize,
                                                                    )]
                                                                    .set_hh_lh(__v558);
                                                                }
                                                                {
                                                                    let __ix559 = self.temp_ptr;
                                                                    let __v560 = self.LR_ptr;
                                                                    __av_mem[crate::ix::U(
                                                                        (__ix559) as usize,
                                                                    )]
                                                                    .set_hh_rh(__v560);
                                                                }
                                                                self.LR_ptr = self.temp_ptr;
                                                            }
                                                            if ((n > min_halfword)
                                                                || ((__av_mem
                                                                    [crate::ix::U((p) as usize)]
                                                                .hh_b1()
                                                                    / R_code)
                                                                    != self.cur_dir))
                                                            {
                                                                {
                                                                    n = (n).wrapping_add(1i32);
                                                                    {
                                                                        let __v561 = (__av_mem
                                                                            [crate::ix::U(
                                                                                (p) as usize,
                                                                            )]
                                                                        .hh_b1())
                                                                        .wrapping_add(1i32);
                                                                        __av_mem[crate::ix::U(
                                                                            (p) as usize,
                                                                        )]
                                                                        .set_hh_b1(__v561);
                                                                    }
                                                                }
                                                            } else {
                                                                {
                                                                    __av_mem[crate::ix::U(
                                                                        (p) as usize,
                                                                    )]
                                                                    .set_hh_b0(kern_node);
                                                                    m = (m).wrapping_add(1i32);
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                            edge_node => {
                                                // §1726
                                                self.confusion(2056i32);
                                            }
                                            _ => {
                                                break 'l_L15_f;
                                            }
                                        }
                                        self.cur_h = (self.cur_h).wrapping_add(self.rule_wd);
                                    }
                                    __av_mem[crate::ix::U((p) as usize)].set_hh_rh(l);
                                    if (__av_mem[crate::ix::U((p) as usize)].hh_b0() == kern_node) {
                                        if ((self.rule_wd == 0i32) || (l == null)) {
                                            {
                                                self.free_node(p, medium_node_size);
                                                p = l;
                                            }
                                        }
                                    }
                                    l = p;
                                    p = q;
                                }
                            }
                            break 'l_reswitch_b;
                        }
                    }
                    // §1724
                    if (((t == null) && (m == min_halfword)) && (n == min_halfword)) {
                        break 'l_done_f;
                    }
                    p = self.new_math(0i32, __av_mem[crate::ix::U((self.LR_ptr) as usize)].hh_lh());
                    self.LR_problems = (self.LR_problems).wrapping_add(10000i32);
                }
            }
        }
        reverse = l;
        reverse
    }

    /// The recursive procedures `hlist_out` and `vlist_out` each have local variables
    /// `save_h` and `save_v` to hold the values of `dvi_h` and `dvi_v` just before
    /// entering a new level of recursion.  In effect, the values of `save_h` and
    /// `save_v` on \TeX's run-time stack correspond to the values of `h` and `v`
    /// that a \.{DVI}-reading program will push onto its coordinate stack.
    // §648
    pub fn hlist_out(&mut self) {
        let mut base_line: scaled = 0; // §648
        let mut left_edge: scaled = 0; // §648
        let mut save_h: scaled = 0; // §648
        let mut save_v: scaled = 0; // §648
        let mut this_box: halfword = 0; // §648
        let mut g_order: glue_ord = 0; // §648
        let mut g_sign: i32 = 0; // §648
        let mut p: halfword = 0; // §648
        let mut save_loc: i32 = 0; // §648
        let mut leader_box: halfword = 0; // §648
        let mut leader_wd: scaled = 0; // §648
        let mut lx: scaled = 0; // §648
        let mut outer_doing_leaders: bool = false; // §648
        let mut edge: scaled = 0; // §648
        let mut prev_p: halfword = 0; // §648
        let mut glue_temp: f64 = 0.0; // §648
        let mut cur_glue: f64 = 0.0; // §648
        let mut cur_g: scaled = 0; // §648
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        cur_g = 0i32;
        cur_glue = 0.0f64;
        this_box = self.temp_ptr;
        g_order = __av_mem[crate::ix::U(((this_box).wrapping_add(5i32)) as usize)].hh_b1();
        g_sign = __av_mem[crate::ix::U(((this_box).wrapping_add(5i32)) as usize)].hh_b0();
        p = __av_mem[crate::ix::U(((this_box).wrapping_add(5i32)) as usize)].hh_rh();
        self.cur_s = (self.cur_s).wrapping_add(1i32);
        if (self.cur_s > 0i32) {
            {
                self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] = push;
                self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                if (self.dvi_ptr == self.dvi_limit) {
                    self.dvi_swap();
                }
            }
        }
        if (self.cur_s > self.max_push) {
            self.max_push = self.cur_s;
        }
        save_loc = (self.dvi_offset).wrapping_add(self.dvi_ptr);
        base_line = self.cur_v;
        prev_p = (this_box).wrapping_add(5i32);
        // §1715
        if (self.eTeX_mode == 1i32) {
            {
                // §1711
                {
                    self.temp_ptr = self.get_avail();
                    {
                        let __ix562 = self.temp_ptr;
                        __av_mem[crate::ix::U((__ix562) as usize)].set_hh_lh(before);
                    }
                    {
                        let __ix563 = self.temp_ptr;
                        let __v564 = self.LR_ptr;
                        __av_mem[crate::ix::U((__ix563) as usize)].set_hh_rh(__v564);
                    }
                    self.LR_ptr = self.temp_ptr;
                }
                // §1715
                if (__av_mem[crate::ix::U((this_box) as usize)].hh_b1() == dlist) {
                    if (self.cur_dir == right_to_left) {
                        {
                            self.cur_dir = left_to_right;
                            self.cur_h = (self.cur_h).wrapping_sub(
                                __av_mem[crate::ix::U(((this_box).wrapping_add(1i32)) as usize)]
                                    .int(),
                            );
                        }
                    } else {
                        __av_mem[crate::ix::U((this_box) as usize)].set_hh_b1(0i32);
                    }
                }
                if ((self.cur_dir == right_to_left)
                    && (__av_mem[crate::ix::U((this_box) as usize)].hh_b1() != reversed))
                {
                    // §1722
                    {
                        save_h = self.cur_h;
                        self.temp_ptr = p;
                        p = self.new_kern(0i32);
                        __av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].set_int(0i32);
                        __av_mem[crate::ix::U((prev_p) as usize)].set_hh_rh(p);
                        self.cur_h = 0i32;
                        {
                            let __v565 = {
                                let mut __f2 = ::core::mem::take(&mut cur_g);
                                let mut __f3 = ::core::mem::take(&mut cur_glue);
                                let __r = self.reverse(this_box, null, &mut __f2, &mut __f3);
                                cur_g = __f2;
                                cur_glue = __f3;
                                __r
                            };
                            __av_mem[crate::ix::U((p) as usize)].set_hh_rh(__v565);
                        }
                        {
                            let __v566 = (self.cur_h).wrapping_neg();
                            __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)]
                                .set_int(__v566);
                        }
                        self.cur_h = save_h;
                        __av_mem[crate::ix::U((this_box) as usize)].set_hh_b1(reversed);
                    }
                }
            }
        }
        // §648
        left_edge = self.cur_h;
        // §1929
        self.synctex_hlist(this_box);
        // §648
        while (p != null) {
            'l_reswitch_b: loop {
                // §649
                if (p >= self.hi_mem_min) {
                    {
                        if (self.cur_h != self.dvi_h) {
                            {
                                self.movement((self.cur_h).wrapping_sub(self.dvi_h), right1);
                                self.dvi_h = self.cur_h;
                            }
                        }
                        if (self.cur_v != self.dvi_v) {
                            {
                                self.movement((self.cur_v).wrapping_sub(self.dvi_v), down1);
                                self.dvi_v = self.cur_v;
                            }
                        }
                        loop {
                            'l_continue_f: {
                                self.f = __av_mem[crate::ix::U((p) as usize)].hh_b0();
                                self.c = __av_mem[crate::ix::U((p) as usize)].hh_b1();
                                if (self.f != self.dvi_f) {
                                    // §650
                                    {
                                        if (!(*self
                                            .font_used
                                            .at::<9001>(crate::ix::U((self.f) as usize))))
                                        {
                                            {
                                                self.dvi_font_def(self.f);
                                                {
                                                    let __ix567 = self.f;
                                                    let __v568 = true;
                                                    self.font_used
                                                        [crate::ix::U((__ix567) as usize)] = __v568;
                                                }
                                            }
                                        }
                                        if (self.f <= 64i32) {
                                            {
                                                {
                                                    let __ix569 = self.dvi_ptr;
                                                    let __v570 = (self.f).wrapping_add(170i32);
                                                    self.dvi_buf
                                                        [crate::ix::U((__ix569) as usize)] = __v570;
                                                }
                                                self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                                                if (self.dvi_ptr == self.dvi_limit) {
                                                    self.dvi_swap();
                                                }
                                            }
                                        } else {
                                            if (self.f <= 256i32) {
                                                {
                                                    {
                                                        self.dvi_buf[crate::ix::U(
                                                            (self.dvi_ptr) as usize,
                                                        )] = fnt1;
                                                        self.dvi_ptr =
                                                            (self.dvi_ptr).wrapping_add(1i32);
                                                        if (self.dvi_ptr == self.dvi_limit) {
                                                            self.dvi_swap();
                                                        }
                                                    }
                                                    {
                                                        {
                                                            let __ix571 = self.dvi_ptr;
                                                            let __v572 =
                                                                (self.f).wrapping_sub(1i32);
                                                            self.dvi_buf[crate::ix::U(
                                                                (__ix571) as usize,
                                                            )] = __v572;
                                                        }
                                                        self.dvi_ptr =
                                                            (self.dvi_ptr).wrapping_add(1i32);
                                                        if (self.dvi_ptr == self.dvi_limit) {
                                                            self.dvi_swap();
                                                        }
                                                    }
                                                }
                                            } else {
                                                {
                                                    {
                                                        self.dvi_buf[crate::ix::U(
                                                            (self.dvi_ptr) as usize,
                                                        )] = 236i32;
                                                        self.dvi_ptr =
                                                            (self.dvi_ptr).wrapping_add(1i32);
                                                        if (self.dvi_ptr == self.dvi_limit) {
                                                            self.dvi_swap();
                                                        }
                                                    }
                                                    {
                                                        {
                                                            let __ix573 = self.dvi_ptr;
                                                            let __v574 = ((self.f)
                                                                .wrapping_sub(1i32)
                                                                / 256i32);
                                                            self.dvi_buf[crate::ix::U(
                                                                (__ix573) as usize,
                                                            )] = __v574;
                                                        }
                                                        self.dvi_ptr =
                                                            (self.dvi_ptr).wrapping_add(1i32);
                                                        if (self.dvi_ptr == self.dvi_limit) {
                                                            self.dvi_swap();
                                                        }
                                                    }
                                                    {
                                                        {
                                                            let __ix575 = self.dvi_ptr;
                                                            let __v576 = ((self.f)
                                                                .wrapping_sub(1i32)
                                                                % 256i32);
                                                            self.dvi_buf[crate::ix::U(
                                                                (__ix575) as usize,
                                                            )] = __v576;
                                                        }
                                                        self.dvi_ptr =
                                                            (self.dvi_ptr).wrapping_add(1i32);
                                                        if (self.dvi_ptr == self.dvi_limit) {
                                                            self.dvi_swap();
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                        self.dvi_f = self.f;
                                    }
                                }
                                // §649
                                if ((*self.font_ec.at::<9001>(crate::ix::U((self.f) as usize)))
                                    >= self.c)
                                {
                                    if ((*self.font_bc.at::<9001>(crate::ix::U((self.f) as usize)))
                                        <= self.c)
                                    {
                                        if ((*self.font_info.at::<8000001>(crate::ix::U(
                                            ((*self
                                                .char_base
                                                .at::<9001>(crate::ix::U((self.f) as usize)))
                                            .wrapping_add(self.c))
                                                as usize,
                                        )))
                                        .qqqq_b0()
                                            > min_quarterword)
                                        {
                                            {
                                                if (self.c >= 128i32) {
                                                    {
                                                        self.dvi_buf[crate::ix::U(
                                                            (self.dvi_ptr) as usize,
                                                        )] = set1;
                                                        self.dvi_ptr =
                                                            (self.dvi_ptr).wrapping_add(1i32);
                                                        if (self.dvi_ptr == self.dvi_limit) {
                                                            self.dvi_swap();
                                                        }
                                                    }
                                                }
                                                {
                                                    {
                                                        let __ix577 = self.dvi_ptr;
                                                        let __v578 = self.c;
                                                        self.dvi_buf
                                                            [crate::ix::U((__ix577) as usize)] =
                                                            __v578;
                                                    }
                                                    self.dvi_ptr =
                                                        (self.dvi_ptr).wrapping_add(1i32);
                                                    if (self.dvi_ptr == self.dvi_limit) {
                                                        self.dvi_swap();
                                                    }
                                                }
                                                self.cur_h = (self.cur_h).wrapping_add(
                                                    (*self.font_info.at::<8000001>(crate::ix::U(
                                                        ((*self.width_base.at::<9001>(
                                                            crate::ix::U((self.f) as usize),
                                                        ))
                                                        .wrapping_add(
                                                            (*self.font_info.at::<8000001>(
                                                                crate::ix::U(
                                                                    ((*self.char_base.at::<9001>(
                                                                        crate::ix::U(
                                                                            (self.f) as usize,
                                                                        ),
                                                                    ))
                                                                    .wrapping_add(self.c))
                                                                        as usize,
                                                                ),
                                                            ))
                                                            .qqqq_b0(),
                                                        ))
                                                            as usize,
                                                    )))
                                                    .int(),
                                                );
                                                break 'l_continue_f;
                                            }
                                        }
                                    }
                                }
                                if self.mltex_enabled_p {
                                    // §1901
                                    {
                                        'l_found_f: {
                                            // §1904
                                            if (self.c
                                                >= __av_eqtb
                                                    [crate::ix::U(((29332i32) - 1) as usize)]
                                                .int())
                                            {
                                                if (self.c
                                                    <= __av_eqtb
                                                        [crate::ix::U(((29333i32) - 1) as usize)]
                                                    .int())
                                                {
                                                    if (__av_eqtb[crate::ix::U(
                                                        (((char_sub_code_base)
                                                            .wrapping_add(self.c))
                                                            - 1)
                                                            as usize,
                                                    )]
                                                    .hh_rh()
                                                        > 0i32)
                                                    {
                                                        {
                                                            self.base_c = (__av_eqtb[crate::ix::U(
                                                                (((char_sub_code_base)
                                                                    .wrapping_add(self.c))
                                                                    - 1)
                                                                    as usize,
                                                            )]
                                                            .hh_rh()
                                                                % 256i32);
                                                            self.accent_c = (__av_eqtb
                                                                [crate::ix::U(
                                                                    (((char_sub_code_base)
                                                                        .wrapping_add(self.c))
                                                                        - 1)
                                                                        as usize,
                                                                )]
                                                            .hh_rh()
                                                                / 256i32);
                                                            if ((*self.font_ec.at::<9001>(
                                                                crate::ix::U((self.f) as usize),
                                                            )) >= self.base_c)
                                                            {
                                                                if ((*self.font_bc.at::<9001>(
                                                                    crate::ix::U((self.f) as usize),
                                                                )) <= self.base_c)
                                                                {
                                                                    if ((*self.font_ec.at::<9001>(
                                                                        crate::ix::U(
                                                                            (self.f) as usize,
                                                                        ),
                                                                    )) >= self.accent_c)
                                                                    {
                                                                        if ((*self
                                                                            .font_bc
                                                                            .at::<9001>(
                                                                                crate::ix::U(
                                                                                    (self.f)
                                                                                        as usize,
                                                                                ),
                                                                            ))
                                                                            <= self.accent_c)
                                                                        {
                                                                            {
                                                                                self.ia_c = { let __s579 = (((*self.char_base.at::<9001>(crate::ix::U((self.f) as usize)))).wrapping_add(self.effective_char(true, self.f, self.accent_c))) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s579))) }.qqqq();
                                                                                self.ib_c = { let __s580 = (((*self.char_base.at::<9001>(crate::ix::U((self.f) as usize)))).wrapping_add(self.effective_char(true, self.f, self.base_c))) as usize; (*self.font_info.at::<8000001>(crate::ix::U(__s580))) }.qqqq();
                                                                                if (self.ib_c.b0() > min_quarterword) {
                                                                                    if (self.ia_c.b0() > min_quarterword) {
                                                                                        break 'l_found_f;
                                                                                    }
                                                                                }
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                            self.begin_diagnostic();
                                                            self.print_nl(2102i32);
                                                            self.print(self.c);
                                                            self.print(1642i32);
                                                            self.print(self.accent_c);
                                                            self.print(32i32);
                                                            self.print(self.base_c);
                                                            self.print(999i32);
                                                            self.slow_print(
                                                                (*self.font_name.at::<9001>(
                                                                    crate::ix::U((self.f) as usize),
                                                                )),
                                                            );
                                                            self.print_char(33i32);
                                                            self.end_diagnostic(false);
                                                            break 'l_continue_f;
                                                        }
                                                    }
                                                }
                                            }
                                            self.begin_diagnostic();
                                            self.print_nl(998i32);
                                            self.print(2101i32);
                                            self.print(self.c);
                                            self.print(999i32);
                                            self.slow_print(
                                                (*self
                                                    .font_name
                                                    .at::<9001>(crate::ix::U((self.f) as usize))),
                                            );
                                            self.print_char(33i32);
                                            self.end_diagnostic(false);
                                            break 'l_continue_f;
                                        }
                                        // §1901
                                        if (__av_eqtb[crate::ix::U(((29312i32) - 1) as usize)]
                                            .int()
                                            > 99i32)
                                        {
                                            // §1905
                                            {
                                                self.begin_diagnostic();
                                                self.print_nl(2103i32);
                                                self.print(self.c);
                                                self.print(1642i32);
                                                self.print(self.accent_c);
                                                self.print(32i32);
                                                self.print(self.base_c);
                                                self.print(999i32);
                                                self.slow_print(
                                                    (*self.font_name.at::<9001>(crate::ix::U(
                                                        (self.f) as usize,
                                                    ))),
                                                );
                                                self.print_char(46i32);
                                                self.end_diagnostic(false);
                                            }
                                        }
                                        // §1906
                                        self.base_x_height =
                                            (*self.font_info.at::<8000001>(crate::ix::U(
                                                ((x_height_code).wrapping_add(
                                                    (*self.param_base.at::<9001>(crate::ix::U(
                                                        (self.f) as usize,
                                                    ))),
                                                ))
                                                    as usize,
                                            )))
                                            .int();
                                        self.base_slant =
                                            ((((*self.font_info.at::<8000001>(crate::ix::U(
                                                ((slant_code).wrapping_add(
                                                    (*self.param_base.at::<9001>(crate::ix::U(
                                                        (self.f) as usize,
                                                    ))),
                                                ))
                                                    as usize,
                                            )))
                                            .int())
                                                as f64)
                                                / 65536.0f64);
                                        self.accent_slant = self.base_slant;
                                        self.base_width =
                                            (*self.font_info.at::<8000001>(crate::ix::U(
                                                ((*self
                                                    .width_base
                                                    .at::<9001>(crate::ix::U((self.f) as usize)))
                                                .wrapping_add(self.ib_c.b0()))
                                                    as usize,
                                            )))
                                            .int();
                                        self.base_height =
                                            (*self.font_info.at::<8000001>(crate::ix::U(
                                                ((*self
                                                    .height_base
                                                    .at::<9001>(crate::ix::U((self.f) as usize)))
                                                .wrapping_add((self.ib_c.b1() / 16i32)))
                                                    as usize,
                                            )))
                                            .int();
                                        self.accent_width =
                                            (*self.font_info.at::<8000001>(crate::ix::U(
                                                ((*self
                                                    .width_base
                                                    .at::<9001>(crate::ix::U((self.f) as usize)))
                                                .wrapping_add(self.ia_c.b0()))
                                                    as usize,
                                            )))
                                            .int();
                                        self.accent_height =
                                            (*self.font_info.at::<8000001>(crate::ix::U(
                                                ((*self
                                                    .height_base
                                                    .at::<9001>(crate::ix::U((self.f) as usize)))
                                                .wrapping_add((self.ia_c.b1() / 16i32)))
                                                    as usize,
                                            )))
                                            .int();
                                        self.delta = crate::system::pas_round(
                                            ((((((self.base_width).wrapping_sub(self.accent_width))
                                                as f64)
                                                / 2.0f64)
                                                + (((self.base_height) as f64) * self.base_slant))
                                                - (((self.base_x_height) as f64)
                                                    * self.accent_slant)),
                                        );
                                        self.dvi_h = self.cur_h;
                                        self.cur_h = (self.cur_h).wrapping_add(self.delta);
                                        if (self.cur_h != self.dvi_h) {
                                            {
                                                self.movement(
                                                    (self.cur_h).wrapping_sub(self.dvi_h),
                                                    right1,
                                                );
                                                self.dvi_h = self.cur_h;
                                            }
                                        }
                                        if ((self.base_height != self.base_x_height)
                                            && (self.accent_height > 0i32))
                                        {
                                            {
                                                self.cur_v = (base_line).wrapping_add(
                                                    (self.base_x_height)
                                                        .wrapping_sub(self.base_height),
                                                );
                                                if (self.cur_v != self.dvi_v) {
                                                    {
                                                        self.movement(
                                                            (self.cur_v).wrapping_sub(self.dvi_v),
                                                            down1,
                                                        );
                                                        self.dvi_v = self.cur_v;
                                                    }
                                                }
                                                if (self.accent_c >= 128i32) {
                                                    {
                                                        self.dvi_buf[crate::ix::U(
                                                            (self.dvi_ptr) as usize,
                                                        )] = set1;
                                                        self.dvi_ptr =
                                                            (self.dvi_ptr).wrapping_add(1i32);
                                                        if (self.dvi_ptr == self.dvi_limit) {
                                                            self.dvi_swap();
                                                        }
                                                    }
                                                }
                                                {
                                                    {
                                                        let __ix581 = self.dvi_ptr;
                                                        let __v582 = self.accent_c;
                                                        self.dvi_buf
                                                            [crate::ix::U((__ix581) as usize)] =
                                                            __v582;
                                                    }
                                                    self.dvi_ptr =
                                                        (self.dvi_ptr).wrapping_add(1i32);
                                                    if (self.dvi_ptr == self.dvi_limit) {
                                                        self.dvi_swap();
                                                    }
                                                }
                                                self.cur_v = base_line;
                                            }
                                        } else {
                                            {
                                                if (self.cur_v != self.dvi_v) {
                                                    {
                                                        self.movement(
                                                            (self.cur_v).wrapping_sub(self.dvi_v),
                                                            down1,
                                                        );
                                                        self.dvi_v = self.cur_v;
                                                    }
                                                }
                                                if (self.accent_c >= 128i32) {
                                                    {
                                                        self.dvi_buf[crate::ix::U(
                                                            (self.dvi_ptr) as usize,
                                                        )] = set1;
                                                        self.dvi_ptr =
                                                            (self.dvi_ptr).wrapping_add(1i32);
                                                        if (self.dvi_ptr == self.dvi_limit) {
                                                            self.dvi_swap();
                                                        }
                                                    }
                                                }
                                                {
                                                    {
                                                        let __ix583 = self.dvi_ptr;
                                                        let __v584 = self.accent_c;
                                                        self.dvi_buf
                                                            [crate::ix::U((__ix583) as usize)] =
                                                            __v584;
                                                    }
                                                    self.dvi_ptr =
                                                        (self.dvi_ptr).wrapping_add(1i32);
                                                    if (self.dvi_ptr == self.dvi_limit) {
                                                        self.dvi_swap();
                                                    }
                                                }
                                            }
                                        }
                                        self.cur_h = (self.cur_h).wrapping_add(self.accent_width);
                                        self.dvi_h = self.cur_h;
                                        self.cur_h = (self.cur_h).wrapping_add(
                                            ((self.accent_width).wrapping_neg())
                                                .wrapping_sub(self.delta),
                                        );
                                        if (self.cur_h != self.dvi_h) {
                                            {
                                                self.movement(
                                                    (self.cur_h).wrapping_sub(self.dvi_h),
                                                    right1,
                                                );
                                                self.dvi_h = self.cur_h;
                                            }
                                        }
                                        if (self.cur_v != self.dvi_v) {
                                            {
                                                self.movement(
                                                    (self.cur_v).wrapping_sub(self.dvi_v),
                                                    down1,
                                                );
                                                self.dvi_v = self.cur_v;
                                            }
                                        }
                                        if (self.base_c >= 128i32) {
                                            {
                                                self.dvi_buf
                                                    [crate::ix::U((self.dvi_ptr) as usize)] = set1;
                                                self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                                                if (self.dvi_ptr == self.dvi_limit) {
                                                    self.dvi_swap();
                                                }
                                            }
                                        }
                                        {
                                            {
                                                let __ix585 = self.dvi_ptr;
                                                let __v586 = self.base_c;
                                                self.dvi_buf[crate::ix::U((__ix585) as usize)] =
                                                    __v586;
                                            }
                                            self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                                            if (self.dvi_ptr == self.dvi_limit) {
                                                self.dvi_swap();
                                            }
                                        }
                                        self.cur_h = (self.cur_h).wrapping_add(self.base_width);
                                        self.dvi_h = self.cur_h;
                                    }
                                }
                            }
                            // §649
                            prev_p = __av_mem[crate::ix::U((prev_p) as usize)].hh_rh();
                            p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                            if (!(p >= self.hi_mem_min)) {
                                break;
                            }
                        }
                        // §1932
                        self.synctex_current();
                        // §649
                        self.dvi_h = self.cur_h;
                    }
                } else {
                    // §651
                    {
                        'l_L15_f: {
                            'l_L13_f: {
                                'l_L14_f: {
                                    match __av_mem[crate::ix::U((p) as usize)].hh_b0() {
                                        hlist_node | vlist_node => {
                                            // §652
                                            if (__av_mem
                                                [crate::ix::U(((p).wrapping_add(5i32)) as usize)]
                                            .hh_rh()
                                                == null)
                                            {
                                                {
                                                    // §1931
                                                    if (__av_mem[crate::ix::U((p) as usize)]
                                                        .hh_b0()
                                                        == vlist_node)
                                                    {
                                                        {
                                                            self.synctex_void_vlist(p, this_box);
                                                        }
                                                    } else {
                                                        {
                                                            self.synctex_void_hlist(p, this_box);
                                                        }
                                                    }
                                                    // §652
                                                    self.cur_h = (self.cur_h).wrapping_add(
                                                        __av_mem[crate::ix::U(
                                                            ((p).wrapping_add(1i32)) as usize,
                                                        )]
                                                        .int(),
                                                    );
                                                }
                                            } else {
                                                {
                                                    save_h = self.dvi_h;
                                                    save_v = self.dvi_v;
                                                    self.cur_v = (base_line).wrapping_add(
                                                        __av_mem[crate::ix::U(
                                                            ((p).wrapping_add(4i32)) as usize,
                                                        )]
                                                        .int(),
                                                    );
                                                    self.temp_ptr = p;
                                                    edge = (self.cur_h).wrapping_add(
                                                        __av_mem[crate::ix::U(
                                                            ((p).wrapping_add(1i32)) as usize,
                                                        )]
                                                        .int(),
                                                    );
                                                    if (self.cur_dir == right_to_left) {
                                                        self.cur_h = edge;
                                                    }
                                                    if (__av_mem[crate::ix::U((p) as usize)]
                                                        .hh_b0()
                                                        == vlist_node)
                                                    {
                                                        self.vlist_out();
                                                    } else {
                                                        self.hlist_out();
                                                    }
                                                    self.dvi_h = save_h;
                                                    self.dvi_v = save_v;
                                                    self.cur_h = edge;
                                                    self.cur_v = base_line;
                                                }
                                            }
                                        }
                                        rule_node => {
                                            // §651
                                            {
                                                self.rule_ht = __av_mem[crate::ix::U(
                                                    ((p).wrapping_add(3i32)) as usize,
                                                )]
                                                .int();
                                                self.rule_dp = __av_mem[crate::ix::U(
                                                    ((p).wrapping_add(2i32)) as usize,
                                                )]
                                                .int();
                                                self.rule_wd = __av_mem[crate::ix::U(
                                                    ((p).wrapping_add(1i32)) as usize,
                                                )]
                                                .int();
                                                break 'l_L14_f;
                                            }
                                        }
                                        whatsit_node => {
                                            // §1615
                                            self.out_what(p);
                                        }
                                        glue_node => {
                                            // §654
                                            {
                                                self.g = __av_mem[crate::ix::U(
                                                    ((p).wrapping_add(1i32)) as usize,
                                                )]
                                                .hh_lh();
                                                self.rule_wd = (__av_mem[crate::ix::U(
                                                    ((self.g).wrapping_add(1i32)) as usize,
                                                )]
                                                .int())
                                                .wrapping_sub(cur_g);
                                                if (g_sign != normal) {
                                                    {
                                                        if (g_sign == stretching) {
                                                            {
                                                                if (__av_mem[crate::ix::U(
                                                                    (self.g) as usize,
                                                                )]
                                                                .hh_b0()
                                                                    == g_order)
                                                                {
                                                                    {
                                                                        cur_glue = (cur_glue + ((__av_mem[crate::ix::U(((self.g).wrapping_add(2i32)) as usize)].int()) as f64));
                                                                        glue_temp = (__av_mem
                                                                            [crate::ix::U(
                                                                                ((this_box)
                                                                                    .wrapping_add(
                                                                                        6i32,
                                                                                    ))
                                                                                    as usize,
                                                                            )]
                                                                        .gr()
                                                                            * cur_glue);
                                                                        if (glue_temp
                                                                            > 1000000000.0f64)
                                                                        {
                                                                            glue_temp =
                                                                                1000000000.0f64;
                                                                        } else {
                                                                            if (glue_temp < (-1000000000.0f64)) {
                                                                                glue_temp = (-1000000000.0f64);
                                                                            }
                                                                        }
                                                                        cur_g = crate::system::pas_round(glue_temp);
                                                                    }
                                                                }
                                                            }
                                                        } else {
                                                            if (__av_mem
                                                                [crate::ix::U((self.g) as usize)]
                                                            .hh_b1()
                                                                == g_order)
                                                            {
                                                                {
                                                                    cur_glue = (cur_glue
                                                                        - ((__av_mem[crate::ix::U(
                                                                            ((self.g)
                                                                                .wrapping_add(3i32))
                                                                                as usize,
                                                                        )]
                                                                        .int())
                                                                            as f64));
                                                                    glue_temp = (__av_mem
                                                                        [crate::ix::U(
                                                                            ((this_box)
                                                                                .wrapping_add(6i32))
                                                                                as usize,
                                                                        )]
                                                                    .gr()
                                                                        * cur_glue);
                                                                    if (glue_temp > 1000000000.0f64)
                                                                    {
                                                                        glue_temp = 1000000000.0f64;
                                                                    } else {
                                                                        if (glue_temp
                                                                            < (-1000000000.0f64))
                                                                        {
                                                                            glue_temp =
                                                                                (-1000000000.0f64);
                                                                        }
                                                                    }
                                                                    cur_g =
                                                                        crate::system::pas_round(
                                                                            glue_temp,
                                                                        );
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                                self.rule_wd = (self.rule_wd).wrapping_add(cur_g);
                                                if (self.eTeX_mode == 1i32) {
                                                    // §1700
                                                    if (((g_sign == stretching)
                                                        && (__av_mem
                                                            [crate::ix::U((self.g) as usize)]
                                                        .hh_b0()
                                                            == g_order))
                                                        || ((g_sign == shrinking)
                                                            && (__av_mem
                                                                [crate::ix::U((self.g) as usize)]
                                                            .hh_b1()
                                                                == g_order)))
                                                    {
                                                        {
                                                            {
                                                                if (__av_mem[crate::ix::U(
                                                                    (self.g) as usize,
                                                                )]
                                                                .hh_rh()
                                                                    == null)
                                                                {
                                                                    self.free_node(
                                                                        self.g,
                                                                        glue_spec_size,
                                                                    );
                                                                } else {
                                                                    {
                                                                        let __ix587 = self.g;
                                                                        let __v588 = (__av_mem
                                                                            [crate::ix::U(
                                                                                (self.g) as usize,
                                                                            )]
                                                                        .hh_rh())
                                                                        .wrapping_sub(1i32);
                                                                        __av_mem[crate::ix::U(
                                                                            (__ix587) as usize,
                                                                        )]
                                                                        .set_hh_rh(__v588);
                                                                    }
                                                                }
                                                            }
                                                            if (__av_mem
                                                                [crate::ix::U((p) as usize)]
                                                            .hh_b1()
                                                                < a_leaders)
                                                            {
                                                                {
                                                                    __av_mem[crate::ix::U(
                                                                        (p) as usize,
                                                                    )]
                                                                    .set_hh_b0(kern_node);
                                                                    {
                                                                        let __v589 = self.rule_wd;
                                                                        __av_mem[crate::ix::U(
                                                                            ((p).wrapping_add(1i32))
                                                                                as usize,
                                                                        )]
                                                                        .set_int(__v589);
                                                                    }
                                                                }
                                                            } else {
                                                                {
                                                                    self.g = self
                                                                        .get_node(glue_spec_size);
                                                                    {
                                                                        let __ix590 = self.g;
                                                                        __av_mem[crate::ix::U(
                                                                            (__ix590) as usize,
                                                                        )]
                                                                        .set_hh_b0(4i32);
                                                                    }
                                                                    {
                                                                        let __ix591 = self.g;
                                                                        __av_mem[crate::ix::U(
                                                                            (__ix591) as usize,
                                                                        )]
                                                                        .set_hh_b1(4i32);
                                                                    }
                                                                    {
                                                                        let __ix592 = (self.g)
                                                                            .wrapping_add(1i32);
                                                                        let __v593 = self.rule_wd;
                                                                        __av_mem[crate::ix::U(
                                                                            (__ix592) as usize,
                                                                        )]
                                                                        .set_int(__v593);
                                                                    }
                                                                    {
                                                                        let __ix594 = (self.g)
                                                                            .wrapping_add(2i32);
                                                                        __av_mem[crate::ix::U(
                                                                            (__ix594) as usize,
                                                                        )]
                                                                        .set_int(0i32);
                                                                    }
                                                                    {
                                                                        let __ix595 = (self.g)
                                                                            .wrapping_add(3i32);
                                                                        __av_mem[crate::ix::U(
                                                                            (__ix595) as usize,
                                                                        )]
                                                                        .set_int(0i32);
                                                                    }
                                                                    {
                                                                        let __v596 = self.g;
                                                                        __av_mem[crate::ix::U(
                                                                            ((p).wrapping_add(1i32))
                                                                                as usize,
                                                                        )]
                                                                        .set_hh_lh(__v596);
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                                // §654
                                                if (__av_mem[crate::ix::U((p) as usize)].hh_b1()
                                                    >= a_leaders)
                                                {
                                                    // §655
                                                    {
                                                        leader_box = __av_mem[crate::ix::U(
                                                            ((p).wrapping_add(1i32)) as usize,
                                                        )]
                                                        .hh_rh();
                                                        if (__av_mem
                                                            [crate::ix::U((leader_box) as usize)]
                                                        .hh_b0()
                                                            == rule_node)
                                                        {
                                                            {
                                                                self.rule_ht = __av_mem
                                                                    [crate::ix::U(
                                                                        ((leader_box)
                                                                            .wrapping_add(3i32))
                                                                            as usize,
                                                                    )]
                                                                .int();
                                                                self.rule_dp = __av_mem
                                                                    [crate::ix::U(
                                                                        ((leader_box)
                                                                            .wrapping_add(2i32))
                                                                            as usize,
                                                                    )]
                                                                .int();
                                                                break 'l_L14_f;
                                                            }
                                                        }
                                                        leader_wd = __av_mem[crate::ix::U(
                                                            ((leader_box).wrapping_add(1i32))
                                                                as usize,
                                                        )]
                                                        .int();
                                                        if ((leader_wd > 0i32)
                                                            && (self.rule_wd > 0i32))
                                                        {
                                                            {
                                                                self.rule_wd = (self.rule_wd)
                                                                    .wrapping_add(10i32);
                                                                if (self.cur_dir == right_to_left) {
                                                                    self.cur_h = (self.cur_h)
                                                                        .wrapping_sub(10i32);
                                                                }
                                                                edge = (self.cur_h)
                                                                    .wrapping_add(self.rule_wd);
                                                                lx = 0i32;
                                                                // §656
                                                                if (__av_mem
                                                                    [crate::ix::U((p) as usize)]
                                                                .hh_b1()
                                                                    == a_leaders)
                                                                {
                                                                    {
                                                                        save_h = self.cur_h;
                                                                        self.cur_h = (left_edge)
                                                                            .wrapping_add(
                                                                            (leader_wd)
                                                                                .wrapping_mul(
                                                                                ((self.cur_h)
                                                                                    .wrapping_sub(
                                                                                        left_edge,
                                                                                    ))
                                                                                .total_div(
                                                                                    leader_wd,
                                                                                ),
                                                                            ),
                                                                        );
                                                                        if (self.cur_h < save_h) {
                                                                            self.cur_h = (self
                                                                                .cur_h)
                                                                                .wrapping_add(
                                                                                    leader_wd,
                                                                                );
                                                                        }
                                                                    }
                                                                } else {
                                                                    {
                                                                        self.lq = (self.rule_wd)
                                                                            .total_div(leader_wd);
                                                                        self.lr = (self.rule_wd)
                                                                            .total_mod(leader_wd);
                                                                        if (__av_mem[crate::ix::U(
                                                                            (p) as usize,
                                                                        )]
                                                                        .hh_b1()
                                                                            == c_leaders)
                                                                        {
                                                                            self.cur_h = (self
                                                                                .cur_h)
                                                                                .wrapping_add(
                                                                                    (self.lr
                                                                                        / 2i32),
                                                                                );
                                                                        } else {
                                                                            {
                                                                                lx = (self.lr).total_div((self.lq).wrapping_add(1i32));
                                                                                self.cur_h = (self.cur_h).wrapping_add(((self.lr).wrapping_sub(((self.lq).wrapping_sub(1i32)).wrapping_mul(lx)) / 2i32));
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                                // §655
                                                                while ((self.cur_h)
                                                                    .wrapping_add(leader_wd)
                                                                    <= edge)
                                                                {
                                                                    // §657
                                                                    {
                                                                        self.cur_v = (base_line)
                                                                            .wrapping_add(
                                                                            __av_mem[crate::ix::U(
                                                                                ((leader_box)
                                                                                    .wrapping_add(
                                                                                        4i32,
                                                                                    ))
                                                                                    as usize,
                                                                            )]
                                                                            .int(),
                                                                        );
                                                                        if (self.cur_v
                                                                            != self.dvi_v)
                                                                        {
                                                                            {
                                                                                self.movement((self.cur_v).wrapping_sub(self.dvi_v), down1);
                                                                                self.dvi_v =
                                                                                    self.cur_v;
                                                                            }
                                                                        }
                                                                        save_v = self.dvi_v;
                                                                        if (self.cur_h
                                                                            != self.dvi_h)
                                                                        {
                                                                            {
                                                                                self.movement((self.cur_h).wrapping_sub(self.dvi_h), right1);
                                                                                self.dvi_h =
                                                                                    self.cur_h;
                                                                            }
                                                                        }
                                                                        save_h = self.dvi_h;
                                                                        self.temp_ptr = leader_box;
                                                                        if (self.cur_dir
                                                                            == right_to_left)
                                                                        {
                                                                            self.cur_h = (self
                                                                                .cur_h)
                                                                                .wrapping_add(
                                                                                    leader_wd,
                                                                                );
                                                                        }
                                                                        outer_doing_leaders =
                                                                            self.doing_leaders;
                                                                        self.doing_leaders = true;
                                                                        if (__av_mem[crate::ix::U(
                                                                            (leader_box) as usize,
                                                                        )]
                                                                        .hh_b0()
                                                                            == vlist_node)
                                                                        {
                                                                            self.vlist_out();
                                                                        } else {
                                                                            self.hlist_out();
                                                                        }
                                                                        self.doing_leaders =
                                                                            outer_doing_leaders;
                                                                        self.dvi_v = save_v;
                                                                        self.dvi_h = save_h;
                                                                        self.cur_v = base_line;
                                                                        self.cur_h = ((save_h)
                                                                            .wrapping_add(
                                                                                leader_wd,
                                                                            ))
                                                                        .wrapping_add(lx);
                                                                    }
                                                                }
                                                                // §655
                                                                if (self.cur_dir == right_to_left) {
                                                                    self.cur_h = edge;
                                                                } else {
                                                                    self.cur_h =
                                                                        (edge).wrapping_sub(10i32);
                                                                }
                                                                break 'l_L15_f;
                                                            }
                                                        }
                                                    }
                                                }
                                                // §654
                                                break 'l_L13_f;
                                            }
                                        }
                                        margin_kern_node => {
                                            // §651
                                            self.cur_h = (self.cur_h).wrapping_add(
                                                __av_mem[crate::ix::U(
                                                    ((p).wrapping_add(1i32)) as usize,
                                                )]
                                                .int(),
                                            );
                                        }
                                        kern_node => {
                                            {
                                                // §1934
                                                self.synctex_kern(p, this_box);
                                                // §651
                                                self.cur_h = (self.cur_h).wrapping_add(
                                                    __av_mem[crate::ix::U(
                                                        ((p).wrapping_add(1i32)) as usize,
                                                    )]
                                                    .int(),
                                                );
                                            }
                                        }
                                        math_node => {
                                            {
                                                // §1935
                                                self.synctex_math(p, this_box);
                                                // §1717
                                                {
                                                    if (self.eTeX_mode == 1i32) {
                                                        // §1718
                                                        {
                                                            if (((__av_mem
                                                                [crate::ix::U((p) as usize)]
                                                            .hh_b1())
                                                                % 2)
                                                                != 0)
                                                            {
                                                                if (__av_mem[crate::ix::U(
                                                                    (self.LR_ptr) as usize,
                                                                )]
                                                                .hh_lh()
                                                                    == ((L_code).wrapping_mul(
                                                                        (__av_mem[crate::ix::U(
                                                                            (p) as usize,
                                                                        )]
                                                                        .hh_b1()
                                                                            / L_code),
                                                                    ))
                                                                    .wrapping_add(3i32))
                                                                {
                                                                    {
                                                                        self.temp_ptr = self.LR_ptr;
                                                                        self.LR_ptr = __av_mem
                                                                            [crate::ix::U(
                                                                                (self.temp_ptr)
                                                                                    as usize,
                                                                            )]
                                                                        .hh_rh();
                                                                        {
                                                                            {
                                                                                let __ix597 =
                                                                                    self.temp_ptr;
                                                                                let __v598 =
                                                                                    self.avail;
                                                                                __av_mem[crate::ix::U((__ix597) as usize)].set_hh_rh(__v598);
                                                                            }
                                                                            self.avail =
                                                                                self.temp_ptr;
                                                                        }
                                                                    }
                                                                } else {
                                                                    {
                                                                        if (__av_mem[crate::ix::U(
                                                                            (p) as usize,
                                                                        )]
                                                                        .hh_b1()
                                                                            > L_code)
                                                                        {
                                                                            self.LR_problems =
                                                                                (self.LR_problems)
                                                                                    .wrapping_add(
                                                                                        1i32,
                                                                                    );
                                                                        }
                                                                    }
                                                                }
                                                            } else {
                                                                {
                                                                    {
                                                                        self.temp_ptr =
                                                                            self.get_avail();
                                                                        {
                                                                            let __ix599 =
                                                                                self.temp_ptr;
                                                                            let __v600 = ((L_code).wrapping_mul((__av_mem[crate::ix::U((p) as usize)].hh_b1() / L_code))).wrapping_add(3i32);
                                                                            __av_mem[crate::ix::U(
                                                                                (__ix599) as usize,
                                                                            )]
                                                                            .set_hh_lh(__v600);
                                                                        }
                                                                        {
                                                                            let __ix601 =
                                                                                self.temp_ptr;
                                                                            let __v602 =
                                                                                self.LR_ptr;
                                                                            __av_mem[crate::ix::U(
                                                                                (__ix601) as usize,
                                                                            )]
                                                                            .set_hh_rh(__v602);
                                                                        }
                                                                        self.LR_ptr = self.temp_ptr;
                                                                    }
                                                                    if ((__av_mem[crate::ix::U(
                                                                        (p) as usize,
                                                                    )]
                                                                    .hh_b1()
                                                                        / R_code)
                                                                        != self.cur_dir)
                                                                    {
                                                                        // §1723
                                                                        {
                                                                            save_h = self.cur_h;
                                                                            self.temp_ptr = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                                                                            self.rule_wd = __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].int();
                                                                            self.free_node(
                                                                                p,
                                                                                medium_node_size,
                                                                            );
                                                                            self.cur_dir = (1i32)
                                                                                .wrapping_sub(
                                                                                    self.cur_dir,
                                                                                );
                                                                            p = self.new_edge(
                                                                                self.cur_dir,
                                                                                self.rule_wd,
                                                                            );
                                                                            __av_mem[crate::ix::U(
                                                                                (prev_p) as usize,
                                                                            )]
                                                                            .set_hh_rh(p);
                                                                            self.cur_h = ((self
                                                                                .cur_h)
                                                                                .wrapping_sub(
                                                                                    left_edge,
                                                                                ))
                                                                            .wrapping_add(
                                                                                self.rule_wd,
                                                                            );
                                                                            {
                                                                                let __v603 = {
                                                                                    let __a1 = self.new_edge((1i32).wrapping_sub(self.cur_dir), 0i32);
                                                                                    let mut __f2 = ::core::mem::take(&mut cur_g);
                                                                                    let mut __f3 = ::core::mem::take(&mut cur_glue);
                                                                                    let __r = self
                                                                                        .reverse(
                                                                                        this_box,
                                                                                        __a1,
                                                                                        &mut __f2,
                                                                                        &mut __f3,
                                                                                    );
                                                                                    cur_g = __f2;
                                                                                    cur_glue = __f3;
                                                                                    __r
                                                                                };
                                                                                __av_mem[crate::ix::U((p) as usize)].set_hh_rh(__v603);
                                                                            }
                                                                            {
                                                                                let __v604 =
                                                                                    self.cur_h;
                                                                                __av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].set_int(__v604);
                                                                            }
                                                                            self.cur_dir = (1i32)
                                                                                .wrapping_sub(
                                                                                    self.cur_dir,
                                                                                );
                                                                            self.cur_h = save_h;
                                                                            continue 'l_reswitch_b;
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                            // §1718
                                                            __av_mem[crate::ix::U((p) as usize)]
                                                                .set_hh_b0(kern_node);
                                                        }
                                                    }
                                                    // §1717
                                                    self.cur_h = (self.cur_h).wrapping_add(
                                                        __av_mem[crate::ix::U(
                                                            ((p).wrapping_add(1i32)) as usize,
                                                        )]
                                                        .int(),
                                                    );
                                                }
                                            }
                                        }
                                        ligature_node => {
                                            // §827
                                            {
                                                {
                                                    let __v605 = __av_mem[crate::ix::U(
                                                        ((p).wrapping_add(1i32)) as usize,
                                                    )];
                                                    __av_mem[crate::ix::U((lig_trick) as usize)] =
                                                        __v605;
                                                }
                                                {
                                                    let __v606 = __av_mem
                                                        [crate::ix::U((p) as usize)]
                                                    .hh_rh();
                                                    __av_mem[crate::ix::U((lig_trick) as usize)]
                                                        .set_hh_rh(__v606);
                                                }
                                                p = lig_trick;
                                                continue 'l_reswitch_b;
                                            }
                                        }
                                        edge_node => {
                                            // §1721
                                            {
                                                self.cur_h = (self.cur_h).wrapping_add(
                                                    __av_mem[crate::ix::U(
                                                        ((p).wrapping_add(1i32)) as usize,
                                                    )]
                                                    .int(),
                                                );
                                                left_edge = (self.cur_h).wrapping_add(
                                                    __av_mem[crate::ix::U(
                                                        ((p).wrapping_add(2i32)) as usize,
                                                    )]
                                                    .int(),
                                                );
                                                self.cur_dir =
                                                    __av_mem[crate::ix::U((p) as usize)].hh_b1();
                                            }
                                        }
                                        _ => {
                                            // §651
                                        }
                                    }
                                    break 'l_L15_f;
                                }
                                if (self.rule_ht == (1073741824i32).wrapping_neg()) {
                                    // §653
                                    self.rule_ht = __av_mem
                                        [crate::ix::U(((this_box).wrapping_add(3i32)) as usize)]
                                    .int();
                                }
                                if (self.rule_dp == (1073741824i32).wrapping_neg()) {
                                    self.rule_dp = __av_mem
                                        [crate::ix::U(((this_box).wrapping_add(2i32)) as usize)]
                                    .int();
                                }
                                self.rule_ht = (self.rule_ht).wrapping_add(self.rule_dp);
                                if ((self.rule_ht > 0i32) && (self.rule_wd > 0i32)) {
                                    {
                                        if (self.cur_h != self.dvi_h) {
                                            {
                                                self.movement(
                                                    (self.cur_h).wrapping_sub(self.dvi_h),
                                                    right1,
                                                );
                                                self.dvi_h = self.cur_h;
                                            }
                                        }
                                        self.cur_v = (base_line).wrapping_add(self.rule_dp);
                                        if (self.cur_v != self.dvi_v) {
                                            {
                                                self.movement(
                                                    (self.cur_v).wrapping_sub(self.dvi_v),
                                                    down1,
                                                );
                                                self.dvi_v = self.cur_v;
                                            }
                                        }
                                        {
                                            self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] =
                                                set_rule;
                                            self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                                            if (self.dvi_ptr == self.dvi_limit) {
                                                self.dvi_swap();
                                            }
                                        }
                                        self.dvi_four(self.rule_ht);
                                        self.dvi_four(self.rule_wd);
                                        self.cur_v = base_line;
                                        self.dvi_h = (self.dvi_h).wrapping_add(self.rule_wd);
                                    }
                                }
                            }
                            // §651
                            {
                                self.cur_h = (self.cur_h).wrapping_add(self.rule_wd);
                                // §1933
                                self.synctex_horizontal_rule_or_glue(p, this_box);
                            }
                        }
                        // §651
                        prev_p = p;
                        p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                    }
                }
                break 'l_reswitch_b;
            }
        }
        // §1930
        self.synctex_tsilh(this_box);
        // §1716
        if (self.eTeX_mode == 1i32) {
            {
                // §1719
                {
                    while (__av_mem[crate::ix::U((self.LR_ptr) as usize)].hh_lh() != before) {
                        {
                            if (__av_mem[crate::ix::U((self.LR_ptr) as usize)].hh_lh() > L_code) {
                                self.LR_problems = (self.LR_problems).wrapping_add(10000i32);
                            }
                            {
                                self.temp_ptr = self.LR_ptr;
                                self.LR_ptr =
                                    __av_mem[crate::ix::U((self.temp_ptr) as usize)].hh_rh();
                                {
                                    {
                                        let __ix607 = self.temp_ptr;
                                        let __v608 = self.avail;
                                        __av_mem[crate::ix::U((__ix607) as usize)]
                                            .set_hh_rh(__v608);
                                    }
                                    self.avail = self.temp_ptr;
                                }
                            }
                        }
                    }
                    {
                        self.temp_ptr = self.LR_ptr;
                        self.LR_ptr = __av_mem[crate::ix::U((self.temp_ptr) as usize)].hh_rh();
                        {
                            {
                                let __ix609 = self.temp_ptr;
                                let __v610 = self.avail;
                                __av_mem[crate::ix::U((__ix609) as usize)].set_hh_rh(__v610);
                            }
                            self.avail = self.temp_ptr;
                        }
                    }
                }
                // §1716
                if (__av_mem[crate::ix::U((this_box) as usize)].hh_b1() == dlist) {
                    self.cur_dir = right_to_left;
                }
            }
        }
        // §648
        self.prune_movements(save_loc);
        if (self.cur_s > 0i32) {
            self.dvi_pop(save_loc);
        }
        self.cur_s = (self.cur_s).wrapping_sub(1i32);
    }

    /// The `vlist_out` routine is similar to `hlist_out`, but a bit simpler.
    // §658
    pub fn vlist_out(&mut self) {
        let mut left_edge: scaled = 0; // §658
        let mut top_edge: scaled = 0; // §658
        let mut save_h: scaled = 0; // §658
        let mut save_v: scaled = 0; // §658
        let mut this_box: halfword = 0; // §658
        let mut g_order: glue_ord = 0; // §658
        let mut g_sign: i32 = 0; // §658
        let mut p: halfword = 0; // §658
        let mut save_loc: i32 = 0; // §658
        let mut leader_box: halfword = 0; // §658
        let mut leader_ht: scaled = 0; // §658
        let mut lx: scaled = 0; // §658
        let mut outer_doing_leaders: bool = false; // §658
        let mut edge: scaled = 0; // §658
        let mut glue_temp: f64 = 0.0; // §658
        let mut cur_glue: f64 = 0.0; // §658
        let mut cur_g: scaled = 0; // §658
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        cur_g = 0i32;
        cur_glue = 0.0f64;
        this_box = self.temp_ptr;
        g_order = __av_mem[crate::ix::U(((this_box).wrapping_add(5i32)) as usize)].hh_b1();
        g_sign = __av_mem[crate::ix::U(((this_box).wrapping_add(5i32)) as usize)].hh_b0();
        p = __av_mem[crate::ix::U(((this_box).wrapping_add(5i32)) as usize)].hh_rh();
        self.cur_s = (self.cur_s).wrapping_add(1i32);
        if (self.cur_s > 0i32) {
            {
                self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] = push;
                self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                if (self.dvi_ptr == self.dvi_limit) {
                    self.dvi_swap();
                }
            }
        }
        if (self.cur_s > self.max_push) {
            self.max_push = self.cur_s;
        }
        save_loc = (self.dvi_offset).wrapping_add(self.dvi_ptr);
        left_edge = self.cur_h;
        // §1927
        self.synctex_vlist(this_box);
        // §658
        self.cur_v = (self.cur_v)
            .wrapping_sub(__av_mem[crate::ix::U(((this_box).wrapping_add(3i32)) as usize)].int());
        top_edge = self.cur_v;
        while (p != null) {
            // §659
            {
                'l_L15_f: {
                    if (p >= self.hi_mem_min) {
                        self.confusion(1002i32);
                    } else {
                        // §660
                        {
                            'l_L13_f: {
                                'l_L14_f: {
                                    match __av_mem[crate::ix::U((p) as usize)].hh_b0() {
                                        hlist_node | vlist_node => {
                                            // §661
                                            if (__av_mem
                                                [crate::ix::U(((p).wrapping_add(5i32)) as usize)]
                                            .hh_rh()
                                                == null)
                                            {
                                                {
                                                    self.cur_v = (self.cur_v).wrapping_add(
                                                        __av_mem[crate::ix::U(
                                                            ((p).wrapping_add(3i32)) as usize,
                                                        )]
                                                        .int(),
                                                    );
                                                    // §1931
                                                    if (__av_mem[crate::ix::U((p) as usize)]
                                                        .hh_b0()
                                                        == vlist_node)
                                                    {
                                                        {
                                                            self.synctex_void_vlist(p, this_box);
                                                        }
                                                    } else {
                                                        {
                                                            self.synctex_void_hlist(p, this_box);
                                                        }
                                                    }
                                                    // §661
                                                    self.cur_v = (self.cur_v).wrapping_add(
                                                        __av_mem[crate::ix::U(
                                                            ((p).wrapping_add(2i32)) as usize,
                                                        )]
                                                        .int(),
                                                    );
                                                }
                                            } else {
                                                {
                                                    self.cur_v = (self.cur_v).wrapping_add(
                                                        __av_mem[crate::ix::U(
                                                            ((p).wrapping_add(3i32)) as usize,
                                                        )]
                                                        .int(),
                                                    );
                                                    if (self.cur_v != self.dvi_v) {
                                                        {
                                                            self.movement(
                                                                (self.cur_v)
                                                                    .wrapping_sub(self.dvi_v),
                                                                down1,
                                                            );
                                                            self.dvi_v = self.cur_v;
                                                        }
                                                    }
                                                    save_h = self.dvi_h;
                                                    save_v = self.dvi_v;
                                                    if (self.cur_dir == right_to_left) {
                                                        self.cur_h = (left_edge).wrapping_sub(
                                                            __av_mem[crate::ix::U(
                                                                ((p).wrapping_add(4i32)) as usize,
                                                            )]
                                                            .int(),
                                                        );
                                                    } else {
                                                        self.cur_h = (left_edge).wrapping_add(
                                                            __av_mem[crate::ix::U(
                                                                ((p).wrapping_add(4i32)) as usize,
                                                            )]
                                                            .int(),
                                                        );
                                                    }
                                                    self.temp_ptr = p;
                                                    if (__av_mem[crate::ix::U((p) as usize)]
                                                        .hh_b0()
                                                        == vlist_node)
                                                    {
                                                        self.vlist_out();
                                                    } else {
                                                        self.hlist_out();
                                                    }
                                                    self.dvi_h = save_h;
                                                    self.dvi_v = save_v;
                                                    self.cur_v = (save_v).wrapping_add(
                                                        __av_mem[crate::ix::U(
                                                            ((p).wrapping_add(2i32)) as usize,
                                                        )]
                                                        .int(),
                                                    );
                                                    self.cur_h = left_edge;
                                                }
                                            }
                                        }
                                        rule_node => {
                                            // §660
                                            {
                                                self.rule_ht = __av_mem[crate::ix::U(
                                                    ((p).wrapping_add(3i32)) as usize,
                                                )]
                                                .int();
                                                self.rule_dp = __av_mem[crate::ix::U(
                                                    ((p).wrapping_add(2i32)) as usize,
                                                )]
                                                .int();
                                                self.rule_wd = __av_mem[crate::ix::U(
                                                    ((p).wrapping_add(1i32)) as usize,
                                                )]
                                                .int();
                                                break 'l_L14_f;
                                            }
                                        }
                                        whatsit_node => {
                                            // §1614
                                            self.out_what(p);
                                        }
                                        glue_node => {
                                            // §663
                                            {
                                                self.g = __av_mem[crate::ix::U(
                                                    ((p).wrapping_add(1i32)) as usize,
                                                )]
                                                .hh_lh();
                                                self.rule_ht = (__av_mem[crate::ix::U(
                                                    ((self.g).wrapping_add(1i32)) as usize,
                                                )]
                                                .int())
                                                .wrapping_sub(cur_g);
                                                if (g_sign != normal) {
                                                    {
                                                        if (g_sign == stretching) {
                                                            {
                                                                if (__av_mem[crate::ix::U(
                                                                    (self.g) as usize,
                                                                )]
                                                                .hh_b0()
                                                                    == g_order)
                                                                {
                                                                    {
                                                                        cur_glue = (cur_glue + ((__av_mem[crate::ix::U(((self.g).wrapping_add(2i32)) as usize)].int()) as f64));
                                                                        glue_temp = (__av_mem
                                                                            [crate::ix::U(
                                                                                ((this_box)
                                                                                    .wrapping_add(
                                                                                        6i32,
                                                                                    ))
                                                                                    as usize,
                                                                            )]
                                                                        .gr()
                                                                            * cur_glue);
                                                                        if (glue_temp
                                                                            > 1000000000.0f64)
                                                                        {
                                                                            glue_temp =
                                                                                1000000000.0f64;
                                                                        } else {
                                                                            if (glue_temp < (-1000000000.0f64)) {
                                                                                glue_temp = (-1000000000.0f64);
                                                                            }
                                                                        }
                                                                        cur_g = crate::system::pas_round(glue_temp);
                                                                    }
                                                                }
                                                            }
                                                        } else {
                                                            if (__av_mem
                                                                [crate::ix::U((self.g) as usize)]
                                                            .hh_b1()
                                                                == g_order)
                                                            {
                                                                {
                                                                    cur_glue = (cur_glue
                                                                        - ((__av_mem[crate::ix::U(
                                                                            ((self.g)
                                                                                .wrapping_add(3i32))
                                                                                as usize,
                                                                        )]
                                                                        .int())
                                                                            as f64));
                                                                    glue_temp = (__av_mem
                                                                        [crate::ix::U(
                                                                            ((this_box)
                                                                                .wrapping_add(6i32))
                                                                                as usize,
                                                                        )]
                                                                    .gr()
                                                                        * cur_glue);
                                                                    if (glue_temp > 1000000000.0f64)
                                                                    {
                                                                        glue_temp = 1000000000.0f64;
                                                                    } else {
                                                                        if (glue_temp
                                                                            < (-1000000000.0f64))
                                                                        {
                                                                            glue_temp =
                                                                                (-1000000000.0f64);
                                                                        }
                                                                    }
                                                                    cur_g =
                                                                        crate::system::pas_round(
                                                                            glue_temp,
                                                                        );
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                                self.rule_ht = (self.rule_ht).wrapping_add(cur_g);
                                                if (__av_mem[crate::ix::U((p) as usize)].hh_b1()
                                                    >= a_leaders)
                                                {
                                                    // §664
                                                    {
                                                        leader_box = __av_mem[crate::ix::U(
                                                            ((p).wrapping_add(1i32)) as usize,
                                                        )]
                                                        .hh_rh();
                                                        if (__av_mem
                                                            [crate::ix::U((leader_box) as usize)]
                                                        .hh_b0()
                                                            == rule_node)
                                                        {
                                                            {
                                                                self.rule_wd = __av_mem
                                                                    [crate::ix::U(
                                                                        ((leader_box)
                                                                            .wrapping_add(1i32))
                                                                            as usize,
                                                                    )]
                                                                .int();
                                                                self.rule_dp = 0i32;
                                                                break 'l_L14_f;
                                                            }
                                                        }
                                                        leader_ht = (__av_mem[crate::ix::U(
                                                            ((leader_box).wrapping_add(3i32))
                                                                as usize,
                                                        )]
                                                        .int())
                                                        .wrapping_add(
                                                            __av_mem[crate::ix::U(
                                                                ((leader_box).wrapping_add(2i32))
                                                                    as usize,
                                                            )]
                                                            .int(),
                                                        );
                                                        if ((leader_ht > 0i32)
                                                            && (self.rule_ht > 0i32))
                                                        {
                                                            {
                                                                self.rule_ht = (self.rule_ht)
                                                                    .wrapping_add(10i32);
                                                                edge = (self.cur_v)
                                                                    .wrapping_add(self.rule_ht);
                                                                lx = 0i32;
                                                                // §665
                                                                if (__av_mem
                                                                    [crate::ix::U((p) as usize)]
                                                                .hh_b1()
                                                                    == a_leaders)
                                                                {
                                                                    {
                                                                        save_v = self.cur_v;
                                                                        self.cur_v = (top_edge)
                                                                            .wrapping_add(
                                                                            (leader_ht)
                                                                                .wrapping_mul(
                                                                                ((self.cur_v)
                                                                                    .wrapping_sub(
                                                                                        top_edge,
                                                                                    ))
                                                                                .total_div(
                                                                                    leader_ht,
                                                                                ),
                                                                            ),
                                                                        );
                                                                        if (self.cur_v < save_v) {
                                                                            self.cur_v = (self
                                                                                .cur_v)
                                                                                .wrapping_add(
                                                                                    leader_ht,
                                                                                );
                                                                        }
                                                                    }
                                                                } else {
                                                                    {
                                                                        self.lq = (self.rule_ht)
                                                                            .total_div(leader_ht);
                                                                        self.lr = (self.rule_ht)
                                                                            .total_mod(leader_ht);
                                                                        if (__av_mem[crate::ix::U(
                                                                            (p) as usize,
                                                                        )]
                                                                        .hh_b1()
                                                                            == c_leaders)
                                                                        {
                                                                            self.cur_v = (self
                                                                                .cur_v)
                                                                                .wrapping_add(
                                                                                    (self.lr
                                                                                        / 2i32),
                                                                                );
                                                                        } else {
                                                                            {
                                                                                lx = (self.lr).total_div((self.lq).wrapping_add(1i32));
                                                                                self.cur_v = (self.cur_v).wrapping_add(((self.lr).wrapping_sub(((self.lq).wrapping_sub(1i32)).wrapping_mul(lx)) / 2i32));
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                                // §664
                                                                while ((self.cur_v)
                                                                    .wrapping_add(leader_ht)
                                                                    <= edge)
                                                                {
                                                                    // §666
                                                                    {
                                                                        if (self.cur_dir
                                                                            == right_to_left)
                                                                        {
                                                                            self.cur_h = (left_edge).wrapping_sub(__av_mem[crate::ix::U(((leader_box).wrapping_add(4i32)) as usize)].int());
                                                                        } else {
                                                                            self.cur_h = (left_edge).wrapping_add(__av_mem[crate::ix::U(((leader_box).wrapping_add(4i32)) as usize)].int());
                                                                        }
                                                                        if (self.cur_h
                                                                            != self.dvi_h)
                                                                        {
                                                                            {
                                                                                self.movement((self.cur_h).wrapping_sub(self.dvi_h), right1);
                                                                                self.dvi_h =
                                                                                    self.cur_h;
                                                                            }
                                                                        }
                                                                        save_h = self.dvi_h;
                                                                        self.cur_v = (self.cur_v)
                                                                            .wrapping_add(
                                                                            __av_mem[crate::ix::U(
                                                                                ((leader_box)
                                                                                    .wrapping_add(
                                                                                        3i32,
                                                                                    ))
                                                                                    as usize,
                                                                            )]
                                                                            .int(),
                                                                        );
                                                                        if (self.cur_v
                                                                            != self.dvi_v)
                                                                        {
                                                                            {
                                                                                self.movement((self.cur_v).wrapping_sub(self.dvi_v), down1);
                                                                                self.dvi_v =
                                                                                    self.cur_v;
                                                                            }
                                                                        }
                                                                        save_v = self.dvi_v;
                                                                        self.temp_ptr = leader_box;
                                                                        outer_doing_leaders =
                                                                            self.doing_leaders;
                                                                        self.doing_leaders = true;
                                                                        if (__av_mem[crate::ix::U(
                                                                            (leader_box) as usize,
                                                                        )]
                                                                        .hh_b0()
                                                                            == vlist_node)
                                                                        {
                                                                            self.vlist_out();
                                                                        } else {
                                                                            self.hlist_out();
                                                                        }
                                                                        self.doing_leaders =
                                                                            outer_doing_leaders;
                                                                        self.dvi_v = save_v;
                                                                        self.dvi_h = save_h;
                                                                        self.cur_h = left_edge;
                                                                        self.cur_v = (((save_v)
                                                                            .wrapping_sub(
                                                                            __av_mem[crate::ix::U(
                                                                                ((leader_box)
                                                                                    .wrapping_add(
                                                                                        3i32,
                                                                                    ))
                                                                                    as usize,
                                                                            )]
                                                                            .int(),
                                                                        ))
                                                                        .wrapping_add(leader_ht))
                                                                        .wrapping_add(lx);
                                                                    }
                                                                }
                                                                // §664
                                                                self.cur_v =
                                                                    (edge).wrapping_sub(10i32);
                                                                break 'l_L15_f;
                                                            }
                                                        }
                                                    }
                                                }
                                                // §663
                                                break 'l_L13_f;
                                            }
                                        }
                                        kern_node => {
                                            // §660
                                            self.cur_v = (self.cur_v).wrapping_add(
                                                __av_mem[crate::ix::U(
                                                    ((p).wrapping_add(1i32)) as usize,
                                                )]
                                                .int(),
                                            );
                                        }
                                        _ => {}
                                    }
                                    break 'l_L15_f;
                                }
                                if (self.rule_wd == (1073741824i32).wrapping_neg()) {
                                    // §662
                                    self.rule_wd = __av_mem
                                        [crate::ix::U(((this_box).wrapping_add(1i32)) as usize)]
                                    .int();
                                }
                                self.rule_ht = (self.rule_ht).wrapping_add(self.rule_dp);
                                self.cur_v = (self.cur_v).wrapping_add(self.rule_ht);
                                if ((self.rule_ht > 0i32) && (self.rule_wd > 0i32)) {
                                    {
                                        if (self.cur_dir == right_to_left) {
                                            self.cur_h = (self.cur_h).wrapping_sub(self.rule_wd);
                                        }
                                        if (self.cur_h != self.dvi_h) {
                                            {
                                                self.movement(
                                                    (self.cur_h).wrapping_sub(self.dvi_h),
                                                    right1,
                                                );
                                                self.dvi_h = self.cur_h;
                                            }
                                        }
                                        if (self.cur_v != self.dvi_v) {
                                            {
                                                self.movement(
                                                    (self.cur_v).wrapping_sub(self.dvi_v),
                                                    down1,
                                                );
                                                self.dvi_v = self.cur_v;
                                            }
                                        }
                                        {
                                            self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] =
                                                put_rule;
                                            self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                                            if (self.dvi_ptr == self.dvi_limit) {
                                                self.dvi_swap();
                                            }
                                        }
                                        self.dvi_four(self.rule_ht);
                                        self.dvi_four(self.rule_wd);
                                        self.cur_h = left_edge;
                                    }
                                }
                                break 'l_L15_f;
                            }
                            // §660
                            self.cur_v = (self.cur_v).wrapping_add(self.rule_ht);
                        }
                    }
                }
                // §659
                p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
            }
        }
        // §1928
        self.synctex_tsilv(this_box);
        // §658
        self.prune_movements(save_loc);
        if (self.cur_s > 0i32) {
            self.dvi_pop(save_loc);
        }
        self.cur_s = (self.cur_s).wrapping_sub(1i32);
    }

    /// The `hlist_out` and `vlist_out` procedures are now complete, so we are
    /// ready for the `dvi_ship_out` routine that gets them started in the first place.
    // §667
    pub fn dvi_ship_out(&mut self, mut p: halfword) {
        let mut page_loc: i32 = 0; // §667
        let mut j: i32 = 0; // §667
        let mut k: i32 = 0; // §667
        let mut s: pool_pointer = 0; // §667
        let mut old_setting: i32 = 0; // §667
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        if (self.synctex_state == synctex_unknown) {
            if (__av_eqtb[crate::ix::U(((29390i32) - 1) as usize)].int() == 0i32) {
                self.synctex_state = synctex_is_off;
            } else {
                self.synctex_state = synctex_on;
            }
        }
        // §1925
        self.synctex_sheet(__av_eqtb[crate::ix::U(((29294i32) - 1) as usize)].int());
        // §667
        {
            'l_done_f: {
                if (__av_eqtb[crate::ix::U(((29311i32) - 1) as usize)].int() > 0i32) {
                    {
                        self.print_nl(345i32);
                        self.print_ln();
                        self.print(1003i32);
                    }
                }
                if (self.term_offset > (self.max_print_line).wrapping_sub(9i32)) {
                    self.print_ln();
                } else {
                    if ((self.term_offset > 0i32) || (self.file_offset > 0i32)) {
                        self.print_char(32i32);
                    }
                }
                self.print_char(91i32);
                j = 9i32;
                while ((__av_eqtb[crate::ix::U((((count_base).wrapping_add(j)) - 1) as usize)]
                    .int()
                    == 0i32)
                    && (j > 0i32))
                {
                    j = (j).wrapping_sub(1i32);
                }
                {
                    let __for_end_4 = j;
                    k = 0i32;
                    while k <= __for_end_4 {
                        {
                            self.print_int(
                                ((__av_eqtb
                                    [crate::ix::U((((count_base).wrapping_add(k)) - 1) as usize)]
                                .int()) as i64),
                            );
                            if (k < j) {
                                self.print_char(46i32);
                            }
                        }
                        k = k.wrapping_add(1);
                    }
                }
                crate::system::break_out(&mut self.term_out);
                if (__av_eqtb[crate::ix::U(((29311i32) - 1) as usize)].int() > 0i32) {
                    {
                        self.print_char(93i32);
                        self.begin_diagnostic();
                        self.show_box(p);
                        self.end_diagnostic(true);
                    }
                }
                // §670
                if ((((__av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int()
                    > max_dimen)
                    || (__av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].int()
                        > max_dimen))
                    || (((__av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int())
                        .wrapping_add(
                            __av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].int(),
                        ))
                    .wrapping_add(__av_eqtb[crate::ix::U(((29922i32) - 1) as usize)].int())
                        > max_dimen))
                    || ((__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].int())
                        .wrapping_add(__av_eqtb[crate::ix::U(((29921i32) - 1) as usize)].int())
                        > max_dimen))
                {
                    {
                        {
                            self.dg_mark();
                            if (self.interaction == error_stop_mode) {}
                            if self.file_line_error_style_p {
                                self.print_file_line();
                            } else {
                                self.print_nl(264i32);
                            }
                            self.print(1007i32);
                        }
                        {
                            self.help_ptr = 2i32;
                            self.help_line[crate::ix::U((1i32) as usize)] = 1008i32;
                            self.help_line[crate::ix::U((0i32) as usize)] = 1009i32;
                        }
                        self.error();
                        if (__av_eqtb[crate::ix::U(((29311i32) - 1) as usize)].int() <= 0i32) {
                            {
                                self.begin_diagnostic();
                                self.print_nl(1010i32);
                                self.show_box(p);
                                self.end_diagnostic(true);
                            }
                        }
                        break 'l_done_f;
                    }
                }
                if (((__av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int())
                    .wrapping_add(__av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].int()))
                .wrapping_add(__av_eqtb[crate::ix::U(((29922i32) - 1) as usize)].int())
                    > self.max_v)
                {
                    self.max_v = ((__av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)]
                        .int())
                    .wrapping_add(__av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].int()))
                    .wrapping_add(__av_eqtb[crate::ix::U(((29922i32) - 1) as usize)].int());
                }
                if ((__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].int())
                    .wrapping_add(__av_eqtb[crate::ix::U(((29921i32) - 1) as usize)].int())
                    > self.max_h)
                {
                    self.max_h = (__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].int())
                        .wrapping_add(__av_eqtb[crate::ix::U(((29921i32) - 1) as usize)].int());
                }
                // §646
                self.dvi_h = 0i32;
                self.dvi_v = 0i32;
                self.cur_h = __av_eqtb[crate::ix::U(((29921i32) - 1) as usize)].int();
                self.dvi_f = null_font;
                // §645
                self.cur_h_offset = __av_eqtb[crate::ix::U(((29921i32) - 1) as usize)].int();
                self.cur_v_offset = __av_eqtb[crate::ix::U(((29922i32) - 1) as usize)].int();
                if (__av_eqtb[crate::ix::U(((29926i32) - 1) as usize)].int() != 0i32) {
                    self.cur_page_width = __av_eqtb[crate::ix::U(((29926i32) - 1) as usize)].int();
                } else {
                    self.cur_page_width =
                        ((__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)].int())
                            .wrapping_add((2i32).wrapping_mul(self.cur_h_offset)))
                        .wrapping_add((2i32).wrapping_mul(4736286i32));
                }
                if (__av_eqtb[crate::ix::U(((29927i32) - 1) as usize)].int() != 0i32) {
                    self.cur_page_height = __av_eqtb[crate::ix::U(((29927i32) - 1) as usize)].int();
                } else {
                    self.cur_page_height =
                        (((__av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int())
                            .wrapping_add(
                                __av_mem[crate::ix::U(((p).wrapping_add(2i32)) as usize)].int(),
                            ))
                        .wrapping_add((2i32).wrapping_mul(self.cur_v_offset)))
                        .wrapping_add((2i32).wrapping_mul(4736286i32));
                }
                // §646
                if (self.output_file_name == 0i32) {
                    {
                        if (self.job_name == 0i32) {
                            self.open_log_file();
                        }
                        self.pack_job_name(960i32);
                        while (!{
                            let mut __f0 = ::core::mem::take(&mut self.dvi_file);
                            let __r = self.b_open_out(&mut __f0);
                            self.dvi_file = __f0;
                            __r
                        }) {
                            self.prompt_file_name(961i32, 960i32);
                        }
                        self.output_file_name = {
                            let mut __f0 = ::core::mem::take(&mut self.dvi_file);
                            let __r = self.b_make_name_string(&mut __f0);
                            self.dvi_file = __f0;
                            __r
                        };
                    }
                }
                if (self.total_pages == 0i32) {
                    {
                        {
                            self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] = pre;
                            self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                            if (self.dvi_ptr == self.dvi_limit) {
                                self.dvi_swap();
                            }
                        }
                        {
                            self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] = id_byte;
                            self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                            if (self.dvi_ptr == self.dvi_limit) {
                                self.dvi_swap();
                            }
                        }
                        self.dvi_four(25400000i32);
                        self.dvi_four(473628672i32);
                        self.prepare_mag();
                        self.dvi_four(__av_eqtb[crate::ix::U(((29294i32) - 1) as usize)].int());
                        if (self.web2c_output_comment_length() >= 0i32) {
                            {
                                {
                                    {
                                        let __ix611 = self.dvi_ptr;
                                        let __v612 = self.web2c_output_comment_length();
                                        self.dvi_buf[crate::ix::U((__ix611) as usize)] = __v612;
                                    }
                                    self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                                    if (self.dvi_ptr == self.dvi_limit) {
                                        self.dvi_swap();
                                    }
                                }
                                {
                                    let __for_end_8 =
                                        (self.web2c_output_comment_length()).wrapping_sub(1i32);
                                    s = 0i32;
                                    while s <= __for_end_8 {
                                        {
                                            {
                                                let __ix613 = self.dvi_ptr;
                                                let __v614 = self.web2c_output_comment_char(s);
                                                self.dvi_buf[crate::ix::U((__ix613) as usize)] =
                                                    __v614;
                                            }
                                            self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                                            if (self.dvi_ptr == self.dvi_limit) {
                                                self.dvi_swap();
                                            }
                                        }
                                        s = s.wrapping_add(1);
                                    }
                                }
                            }
                        } else {
                            {
                                old_setting = self.selector;
                                self.selector = new_string;
                                self.print(1001i32);
                                self.print_int(
                                    ((__av_eqtb[crate::ix::U(((29300i32) - 1) as usize)].int())
                                        as i64),
                                );
                                self.print_char(46i32);
                                self.print_two(
                                    __av_eqtb[crate::ix::U(((29299i32) - 1) as usize)].int(),
                                );
                                self.print_char(46i32);
                                self.print_two(
                                    __av_eqtb[crate::ix::U(((29298i32) - 1) as usize)].int(),
                                );
                                self.print_char(58i32);
                                self.print_two(
                                    (__av_eqtb[crate::ix::U(((29297i32) - 1) as usize)].int()
                                        / 60i32),
                                );
                                self.print_two(
                                    (__av_eqtb[crate::ix::U(((29297i32) - 1) as usize)].int()
                                        % 60i32),
                                );
                                self.selector = old_setting;
                                {
                                    {
                                        let __ix615 = self.dvi_ptr;
                                        let __v616 = (self.pool_ptr).wrapping_sub(
                                            (*self.str_start.at::<500001>(crate::ix::U(
                                                (self.str_ptr) as usize,
                                            ))),
                                        );
                                        self.dvi_buf[crate::ix::U((__ix615) as usize)] = __v616;
                                    }
                                    self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                                    if (self.dvi_ptr == self.dvi_limit) {
                                        self.dvi_swap();
                                    }
                                }
                                {
                                    let __for_end_8 = (self.pool_ptr).wrapping_sub(1i32);
                                    s = (*self
                                        .str_start
                                        .at::<500001>(crate::ix::U((self.str_ptr) as usize)));
                                    while s <= __for_end_8 {
                                        {
                                            {
                                                let __ix617 = self.dvi_ptr;
                                                let __v618 = (*self
                                                    .str_pool
                                                    .at::<6250001>(crate::ix::U((s) as usize)));
                                                self.dvi_buf[crate::ix::U((__ix617) as usize)] =
                                                    __v618;
                                            }
                                            self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                                            if (self.dvi_ptr == self.dvi_limit) {
                                                self.dvi_swap();
                                            }
                                        }
                                        s = s.wrapping_add(1);
                                    }
                                }
                                self.pool_ptr = (*self
                                    .str_start
                                    .at::<500001>(crate::ix::U((self.str_ptr) as usize)));
                            }
                        }
                    }
                }
                // §669
                page_loc = (self.dvi_offset).wrapping_add(self.dvi_ptr);
                {
                    self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] = bop;
                    self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                    if (self.dvi_ptr == self.dvi_limit) {
                        self.dvi_swap();
                    }
                }
                {
                    let __for_end_4 = 9i32;
                    k = 0i32;
                    while k <= __for_end_4 {
                        self.dvi_four(
                            __av_eqtb[crate::ix::U((((count_base).wrapping_add(k)) - 1) as usize)]
                                .int(),
                        );
                        k = k.wrapping_add(1);
                    }
                }
                self.dvi_four(self.last_bop);
                self.last_bop = page_loc;
                self.cur_v = (__av_mem[crate::ix::U(((p).wrapping_add(3i32)) as usize)].int())
                    .wrapping_add(__av_eqtb[crate::ix::U(((29922i32) - 1) as usize)].int());
                self.temp_ptr = p;
                if (__av_mem[crate::ix::U((p) as usize)].hh_b0() == vlist_node) {
                    self.vlist_out();
                } else {
                    self.hlist_out();
                }
                {
                    self.dvi_buf[crate::ix::U((self.dvi_ptr) as usize)] = eop;
                    self.dvi_ptr = (self.dvi_ptr).wrapping_add(1i32);
                    if (self.dvi_ptr == self.dvi_limit) {
                        self.dvi_swap();
                    }
                }
                self.total_pages = (self.total_pages).wrapping_add(1i32);
                self.cur_s = (1i32).wrapping_neg();
            }
            // §667
            if (self.eTeX_mode == 1i32) {
                // §1731
                {
                    if (self.LR_problems > 0i32) {
                        {
                            // §1714
                            {
                                self.print_ln();
                                self.print_nl(2053i32);
                                self.print_int(((self.LR_problems / 10000i32) as i64));
                                self.print(2054i32);
                                self.print_int(((self.LR_problems % 10000i32) as i64));
                                self.print(2055i32);
                                self.LR_problems = 0i32;
                            }
                            // §1731
                            self.print_char(41i32);
                            self.print_ln();
                        }
                    }
                    if ((self.LR_ptr != null) || (self.cur_dir != left_to_right)) {
                        self.confusion(2057i32);
                    }
                }
            }
            // §667
            if (__av_eqtb[crate::ix::U(((29311i32) - 1) as usize)].int() <= 0i32) {
                self.print_char(93i32);
            }
            self.dead_cycles = 0i32;
            crate::system::break_out(&mut self.term_out);
            // §668
            if (__av_eqtb[crate::ix::U(((29308i32) - 1) as usize)].int() > 1i32) {
                {
                    self.print_nl(1004i32);
                    self.print_int(((self.var_used) as i64));
                    self.print_char(38i32);
                    {
                        let __a619_0 = ((self.flashtex_dyn_used()) as i64);
                        self.print_int(__a619_0)
                    };
                    self.print_char(59i32);
                }
            }
            self.flush_node_list(p);
            if (__av_eqtb[crate::ix::U(((29308i32) - 1) as usize)].int() > 1i32) {
                {
                    self.print(1005i32);
                    self.print_int(((self.var_used) as i64));
                    self.print_char(38i32);
                    {
                        let __a620_0 = ((self.flashtex_dyn_used()) as i64);
                        self.print_int(__a620_0)
                    };
                    self.print(1006i32);
                    self.print_int(
                        ((((self.hi_mem_min).wrapping_sub(self.lo_mem_max)).wrapping_sub(1i32))
                            as i64),
                    );
                    self.print_ln();
                }
            }
        }
        // §1926
        self.synctex_teehs();
    }

    /// The subroutines define the corresponding macros so we can use them
    /// in C.
    // §674
    pub fn get_pdf_compress_level(&mut self) -> i32 {
        let mut get_pdf_compress_level: i32 = 0;
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        get_pdf_compress_level = __av_eqtb[crate::ix::U(((29343i32) - 1) as usize)].int();
        get_pdf_compress_level
    }

    /// The subroutines define the corresponding macros so we can use them
    /// in C.
    // §674
    pub fn get_pdf_suppress_warning_dup_map(&mut self) -> i32 {
        let mut get_pdf_suppress_warning_dup_map: i32 = 0;
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        get_pdf_suppress_warning_dup_map = __av_eqtb[crate::ix::U(((29371i32) - 1) as usize)].int();
        get_pdf_suppress_warning_dup_map
    }

    /// The subroutines define the corresponding macros so we can use them
    /// in C.
    // §674
    pub fn get_pdf_suppress_warning_page_group(&mut self) -> i32 {
        let mut get_pdf_suppress_warning_page_group: i32 = 0;
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        get_pdf_suppress_warning_page_group =
            __av_eqtb[crate::ix::U(((29372i32) - 1) as usize)].int();
        get_pdf_suppress_warning_page_group
    }

    /// The subroutines define the corresponding macros so we can use them
    /// in C.
    // §674
    pub fn get_pdf_suppress_ptex_info(&mut self) -> i32 {
        let mut get_pdf_suppress_ptex_info: i32 = 0;
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        get_pdf_suppress_ptex_info = __av_eqtb[crate::ix::U(((29374i32) - 1) as usize)].int();
        get_pdf_suppress_ptex_info
    }

    /// The subroutines define the corresponding macros so we can use them
    /// in C.
    // §674
    pub fn get_pdf_omit_charset(&mut self) -> i32 {
        let mut get_pdf_omit_charset: i32 = 0;
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        get_pdf_omit_charset = __av_eqtb[crate::ix::U(((29375i32) - 1) as usize)].int();
        get_pdf_omit_charset
    }

    /// The subroutines define the corresponding macros so we can use them
    /// in C.
    // §674
    pub fn get_ptex_use_underscore(&mut self) -> bool {
        let mut get_ptex_use_underscore: bool = false;
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        get_ptex_use_underscore = ((__av_eqtb[crate::ix::U(((29378i32) - 1) as usize)].int()
            > 0i32)
            || (__av_eqtb[crate::ix::U(((29351i32) - 1) as usize)].int() >= 2i32));
        get_ptex_use_underscore
    }

    /// The subroutines define the corresponding macros so we can use them
    /// in C.
    // §674
    pub fn get_nullfont(&mut self) -> internal_font_number {
        let mut get_nullfont: internal_font_number = 0;
        get_nullfont = null_font;
        get_nullfont
    }

    /// The subroutines define the corresponding macros so we can use them
    /// in C.
    // §674
    pub fn get_fontbase(&mut self) -> internal_font_number {
        let mut get_fontbase: internal_font_number = 0;
        get_fontbase = font_base;
        get_fontbase
    }

    /// The subroutines define the corresponding macros so we can use them
    /// in C.
    // §674
    pub fn get_nullcs(&mut self) -> halfword {
        let mut get_nullcs: halfword = 0;
        get_nullcs = null_cs;
        get_nullcs
    }

    /// The subroutines define the corresponding macros so we can use them
    /// in C.
    // §674
    pub fn get_nullptr(&mut self) -> halfword {
        let mut get_nullptr: halfword = 0;
        get_nullptr = null;
        get_nullptr
    }

    /// The subroutines define the corresponding macros so we can use them
    /// in C.
    // §674
    pub fn get_tex_int(&mut self, mut code: i32) -> i32 {
        let mut get_tex_int: i32 = 0;
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        get_tex_int = __av_eqtb[crate::ix::U((((int_base).wrapping_add(code)) - 1) as usize)].int();
        get_tex_int
    }

    /// The subroutines define the corresponding macros so we can use them
    /// in C.
    // §674
    pub fn get_tex_dimen(&mut self, mut code: i32) -> scaled {
        let mut get_tex_dimen: scaled = 0;
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        get_tex_dimen =
            __av_eqtb[crate::ix::U((((dimen_base).wrapping_add(code)) - 1) as usize)].int();
        get_tex_dimen
    }

    /// The subroutines define the corresponding macros so we can use them
    /// in C.
    // §674
    pub fn get_x_height(&mut self, mut f: internal_font_number) -> scaled {
        let mut get_x_height: scaled = 0;
        get_x_height = (*self.font_info.at::<8000001>(crate::ix::U(
            ((x_height_code)
                .wrapping_add((*self.param_base.at::<9001>(crate::ix::U((f) as usize)))))
                as usize,
        )))
        .int();
        get_x_height
    }

    /// The subroutines define the corresponding macros so we can use them
    /// in C.
    // §674
    pub fn get_charwidth(&mut self, mut f: internal_font_number, mut c: eight_bits) -> scaled {
        let mut get_charwidth: scaled = 0;
        if ((((*self.font_bc.at::<9001>(crate::ix::U((f) as usize))) <= c)
            && (c <= (*self.font_ec.at::<9001>(crate::ix::U((f) as usize)))))
            && ((*self.font_info.at::<8000001>(crate::ix::U(
                ((*self.char_base.at::<9001>(crate::ix::U((f) as usize))).wrapping_add(c)) as usize,
            )))
            .qqqq_b0()
                > min_quarterword))
        {
            get_charwidth = (*self.font_info.at::<8000001>(crate::ix::U(
                ((*self.width_base.at::<9001>(crate::ix::U((f) as usize))).wrapping_add(
                    (*self.font_info.at::<8000001>(crate::ix::U(
                        ((*self.char_base.at::<9001>(crate::ix::U((f) as usize))).wrapping_add(c))
                            as usize,
                    )))
                    .qqqq_b0(),
                )) as usize,
            )))
            .int();
        } else {
            get_charwidth = 0i32;
        }
        get_charwidth
    }

    /// The subroutines define the corresponding macros so we can use them
    /// in C.
    // §674
    pub fn get_charheight(&mut self, mut f: internal_font_number, mut c: eight_bits) -> scaled {
        let mut get_charheight: scaled = 0;
        if ((((*self.font_bc.at::<9001>(crate::ix::U((f) as usize))) <= c)
            && (c <= (*self.font_ec.at::<9001>(crate::ix::U((f) as usize)))))
            && ((*self.font_info.at::<8000001>(crate::ix::U(
                ((*self.char_base.at::<9001>(crate::ix::U((f) as usize))).wrapping_add(c)) as usize,
            )))
            .qqqq_b0()
                > min_quarterword))
        {
            get_charheight = (*self.font_info.at::<8000001>(crate::ix::U(
                ((*self.height_base.at::<9001>(crate::ix::U((f) as usize))).wrapping_add(
                    ((*self.font_info.at::<8000001>(crate::ix::U(
                        ((*self.char_base.at::<9001>(crate::ix::U((f) as usize))).wrapping_add(c))
                            as usize,
                    )))
                    .qqqq_b1()
                        / 16i32),
                )) as usize,
            )))
            .int();
        } else {
            get_charheight = 0i32;
        }
        get_charheight
    }

    /// The subroutines define the corresponding macros so we can use them
    /// in C.
    // §674
    pub fn get_chardepth(&mut self, mut f: internal_font_number, mut c: eight_bits) -> scaled {
        let mut get_chardepth: scaled = 0;
        if ((((*self.font_bc.at::<9001>(crate::ix::U((f) as usize))) <= c)
            && (c <= (*self.font_ec.at::<9001>(crate::ix::U((f) as usize)))))
            && ((*self.font_info.at::<8000001>(crate::ix::U(
                ((*self.char_base.at::<9001>(crate::ix::U((f) as usize))).wrapping_add(c)) as usize,
            )))
            .qqqq_b0()
                > min_quarterword))
        {
            get_chardepth = (*self.font_info.at::<8000001>(crate::ix::U(
                ((*self.depth_base.at::<9001>(crate::ix::U((f) as usize))).wrapping_add(
                    ((*self.font_info.at::<8000001>(crate::ix::U(
                        ((*self.char_base.at::<9001>(crate::ix::U((f) as usize))).wrapping_add(c))
                            as usize,
                    )))
                    .qqqq_b1()
                        % 16i32),
                )) as usize,
            )))
            .int();
        } else {
            get_chardepth = 0i32;
        }
        get_chardepth
    }

    /// The subroutines define the corresponding macros so we can use them
    /// in C.
    // §674
    pub fn get_quad(&mut self, mut f: internal_font_number) -> scaled {
        let mut get_quad: scaled = 0;
        get_quad = (*self.font_info.at::<8000001>(crate::ix::U(
            ((quad_code).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((f) as usize)))))
                as usize,
        )))
        .int();
        get_quad
    }

    /// The subroutines define the corresponding macros so we can use them
    /// in C.
    // §674
    pub fn get_slant(&mut self, mut f: internal_font_number) -> scaled {
        let mut get_slant: scaled = 0;
        get_slant = (*self.font_info.at::<8000001>(crate::ix::U(
            ((slant_code).wrapping_add((*self.param_base.at::<9001>(crate::ix::U((f) as usize)))))
                as usize,
        )))
        .int();
        get_slant
    }

    /// Helper for debugging purposes:
    // §675
    pub fn short_display_n(&mut self, mut p: i32, mut m: i32) {
        let mut n: i32 = 0; // §675
        let mut i: i32 = 0; // §675
        #[allow(unused_mut)]
        let mut __av_mem = self.mem.view::<5000000>();
        i = 0i32;
        self.font_in_short_display = null_font;
        if (p == null) {
            return;
        }
        while (p > mem_min) {
            {
                if (p >= self.hi_mem_min) {
                    {
                        if (p <= self.mem_end) {
                            {
                                if (__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                    != self.font_in_short_display)
                                {
                                    {
                                        if ((__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                            < font_base)
                                            || (__av_mem[crate::ix::U((p) as usize)].hh_b0()
                                                > font_max))
                                        {
                                            self.print_char(42i32);
                                        } else {
                                            self.print_font_identifier(
                                                __av_mem[crate::ix::U((p) as usize)].hh_b0(),
                                            );
                                        }
                                        self.print_char(32i32);
                                        self.font_in_short_display =
                                            __av_mem[crate::ix::U((p) as usize)].hh_b0();
                                    }
                                }
                                self.print(__av_mem[crate::ix::U((p) as usize)].hh_b1());
                            }
                        }
                    }
                } else {
                    {
                        if ((((__av_mem[crate::ix::U((p) as usize)].hh_b0() == glue_node)
                            || (__av_mem[crate::ix::U((p) as usize)].hh_b0() == disc_node))
                            || (__av_mem[crate::ix::U((p) as usize)].hh_b0() == penalty_node))
                            || ((__av_mem[crate::ix::U((p) as usize)].hh_b0() == kern_node)
                                && (__av_mem[crate::ix::U((p) as usize)].hh_b1() == explicit)))
                        {
                            i = (i).wrapping_add(1i32);
                        }
                        if (i >= m) {
                            return;
                        }
                        if (__av_mem[crate::ix::U((p) as usize)].hh_b0() == disc_node) {
                            {
                                self.print(124i32);
                                self.short_display(
                                    __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)]
                                        .hh_lh(),
                                );
                                self.print(124i32);
                                self.short_display(
                                    __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)]
                                        .hh_rh(),
                                );
                                self.print(124i32);
                                n = __av_mem[crate::ix::U((p) as usize)].hh_b1();
                                while (n > 0i32) {
                                    {
                                        if (__av_mem[crate::ix::U((p) as usize)].hh_rh() != null) {
                                            p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                                        }
                                        n = (n).wrapping_sub(1i32);
                                    }
                                }
                            }
                        } else {
                            // §193
                            match __av_mem[crate::ix::U((p) as usize)].hh_b0() {
                                hlist_node | vlist_node | ins_node | whatsit_node | mark_node
                                | adjust_node | unset_node => {
                                    self.print(313i32);
                                }
                                rule_node => {
                                    self.print_char(124i32);
                                }
                                glue_node => {
                                    if (__av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)]
                                        .hh_lh()
                                        != zero_glue)
                                    {
                                        self.print_char(32i32);
                                    }
                                }
                                math_node => {
                                    if (__av_mem[crate::ix::U((p) as usize)].hh_b1() >= L_code) {
                                        self.print(313i32);
                                    } else {
                                        self.print_char(36i32);
                                    }
                                }
                                ligature_node => {
                                    self.short_display(
                                        __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)]
                                            .hh_rh(),
                                    );
                                }
                                disc_node => {
                                    self.short_display(
                                        __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)]
                                            .hh_lh(),
                                    );
                                    self.short_display(
                                        __av_mem[crate::ix::U(((p).wrapping_add(1i32)) as usize)]
                                            .hh_rh(),
                                    );
                                    n = __av_mem[crate::ix::U((p) as usize)].hh_b1();
                                    while (n > 0i32) {
                                        {
                                            if (__av_mem[crate::ix::U((p) as usize)].hh_rh()
                                                != null)
                                            {
                                                p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                                            }
                                            n = (n).wrapping_sub(1i32);
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }
                // §675
                p = __av_mem[crate::ix::U((p) as usize)].hh_rh();
                if (p == null) {
                    return;
                }
            }
        }
        crate::system::break_out(&mut self.term_out);
    }

    /// We use `pdf_get_mem` to allocate memory in `pdf_mem`.
    // §679
    pub fn pdf_get_mem(&mut self, mut s: i32) -> i32 {
        let mut pdf_get_mem: i32 = 0;
        let mut a: i32 = 0; // §679
        if (s > (sup_pdf_mem_size).wrapping_sub(self.pdf_mem_ptr)) {
            self.overflow(1017i32, self.pdf_mem_size);
        }
        if ((self.pdf_mem_ptr).wrapping_add(s) > self.pdf_mem_size) {
            {
                a = ((0.2f64 * ((self.pdf_mem_size) as f64)) as i32);
                if ((self.pdf_mem_ptr).wrapping_add(s) > (self.pdf_mem_size).wrapping_add(a)) {
                    self.pdf_mem_size = (self.pdf_mem_ptr).wrapping_add(s);
                } else {
                    if (self.pdf_mem_size < (sup_pdf_mem_size).wrapping_sub(a)) {
                        self.pdf_mem_size = (self.pdf_mem_size).wrapping_add(a);
                    } else {
                        self.pdf_mem_size = sup_pdf_mem_size;
                    }
                }
                self.pdf_mem.resize_len(((self.pdf_mem_size) as usize) + 1);
            }
        }
        pdf_get_mem = self.pdf_mem_ptr;
        self.pdf_mem_ptr = (self.pdf_mem_ptr).wrapping_add(s);
        pdf_get_mem
    }

    // §683
    pub fn fix_int(&mut self, mut val: i32, mut min: i32, mut max: i32) -> i32 {
        let mut fix_int: i32 = 0;
        if (val < min) {
            fix_int = min;
        } else {
            if (val > max) {
                fix_int = max;
            } else {
                fix_int = val;
            }
        }
        fix_int
    }

    /// This ensures that `pdf_major_version` and `pdf_minor_version` are set
    /// to reasonable values before any bytes have been written to the generated
    /// PDF file. We also save their current values in case the user tries to
    /// change them later, along with `pdf_objcompresslevel`,
    /// `pdf_image_hicolor`, and various other parameters that must be fixed
    /// before any PDF output happens.
    /// Here also the PDF file is opened by `ensure_pdf_open` and the PDF header
    /// is written.
    // §684
    pub fn check_pdfversion(&mut self) {
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        if (!self.pdf_version_written) {
            {
                self.pdf_version_written = true;
                if (__av_eqtb[crate::ix::U(((29351i32) - 1) as usize)].int() < 1i32) {
                    {
                        {
                            self.dg_mark();
                            if (self.interaction == error_stop_mode) {}
                            if self.file_line_error_style_p {
                                self.print_file_line();
                            } else {
                                self.print_nl(264i32);
                            }
                            self.print(1019i32);
                        }
                        self.print_ln();
                        {
                            self.help_ptr = 2i32;
                            self.help_line[crate::ix::U((1i32) as usize)] = 1020i32;
                            self.help_line[crate::ix::U((0i32) as usize)] = 1021i32;
                        }
                        self.int_error(__av_eqtb[crate::ix::U(((29351i32) - 1) as usize)].int());
                        __av_eqtb[crate::ix::U(((29351i32) - 1) as usize)].set_int(1i32);
                    }
                }
                if ((__av_eqtb[crate::ix::U(((29352i32) - 1) as usize)].int() < 0i32)
                    || (__av_eqtb[crate::ix::U(((29352i32) - 1) as usize)].int() > 9i32))
                {
                    {
                        {
                            self.dg_mark();
                            if (self.interaction == error_stop_mode) {}
                            if self.file_line_error_style_p {
                                self.print_file_line();
                            } else {
                                self.print_nl(264i32);
                            }
                            self.print(1022i32);
                        }
                        self.print_ln();
                        {
                            self.help_ptr = 2i32;
                            self.help_line[crate::ix::U((1i32) as usize)] = 1023i32;
                            self.help_line[crate::ix::U((0i32) as usize)] = 1024i32;
                        }
                        self.int_error(__av_eqtb[crate::ix::U(((29352i32) - 1) as usize)].int());
                        __av_eqtb[crate::ix::U(((29352i32) - 1) as usize)].set_int(4i32);
                    }
                }
                self.fixed_pdf_major_version =
                    __av_eqtb[crate::ix::U(((29351i32) - 1) as usize)].int();
                self.fixed_pdf_minor_version =
                    __av_eqtb[crate::ix::U(((29352i32) - 1) as usize)].int();
                self.fixed_gamma = self.fix_int(
                    __av_eqtb[crate::ix::U(((29356i32) - 1) as usize)].int(),
                    0i32,
                    1000000i32,
                );
                self.fixed_image_gamma = self.fix_int(
                    __av_eqtb[crate::ix::U(((29357i32) - 1) as usize)].int(),
                    0i32,
                    1000000i32,
                );
                self.fixed_image_hicolor = ((self.fix_int(
                    __av_eqtb[crate::ix::U(((29358i32) - 1) as usize)].int(),
                    0i32,
                    1i32,
                )) != 0);
                self.fixed_image_apply_gamma = self.fix_int(
                    __av_eqtb[crate::ix::U(((29359i32) - 1) as usize)].int(),
                    0i32,
                    1i32,
                );
                self.fixed_pdf_objcompresslevel = self.fix_int(
                    __av_eqtb[crate::ix::U(((29363i32) - 1) as usize)].int(),
                    0i32,
                    3i32,
                );
                self.fixed_pdf_draftmode = self.fix_int(
                    __av_eqtb[crate::ix::U(((29368i32) - 1) as usize)].int(),
                    0i32,
                    1i32,
                );
                self.fixed_inclusion_copy_font = self.fix_int(
                    __av_eqtb[crate::ix::U(((29369i32) - 1) as usize)].int(),
                    0i32,
                    1i32,
                );
                if (((self.fixed_pdf_major_version > 1i32)
                    || (self.fixed_pdf_minor_version >= 5i32))
                    && (self.fixed_pdf_objcompresslevel > 0i32))
                {
                    self.pdf_os_enable = true;
                } else {
                    {
                        if (self.fixed_pdf_objcompresslevel > 0i32) {
                            {
                                self.pdf_warning(1025i32, 1026i32, true, true);
                                self.fixed_pdf_objcompresslevel = 0i32;
                            }
                        }
                        self.pdf_os_enable = false;
                    }
                }
                self.ensure_pdf_open();
                self.fix_pdfoutput();
                self.pdf_print(1027i32);
                self.pdf_print_int(((self.fixed_pdf_major_version) as i64));
                self.pdf_print(46i32);
                {
                    self.pdf_print_int(((self.fixed_pdf_minor_version) as i64));
                    {
                        {
                            if (self.pdf_os_mode
                                && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                            {
                                self.pdf_os_get_os_buf(1i32);
                            } else {
                                if ((!self.pdf_os_mode) && (1i32 > self.pdf_buf_size)) {
                                    self.overflow(1018i32, pdf_op_buf_size);
                                } else {
                                    if ((!self.pdf_os_mode)
                                        && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                                    {
                                        self.pdf_flush();
                                    }
                                }
                            }
                        }
                        {
                            self.pdf_buf_set(self.pdf_ptr, pdf_new_line_char);
                            self.pdf_ptr = (self.pdf_ptr).wrapping_add(1i32);
                        }
                    }
                }
                self.pdf_print(37i32);
                {
                    {
                        if (self.pdf_os_mode
                            && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                        {
                            self.pdf_os_get_os_buf(1i32);
                        } else {
                            if ((!self.pdf_os_mode) && (1i32 > self.pdf_buf_size)) {
                                self.overflow(1018i32, pdf_op_buf_size);
                            } else {
                                if ((!self.pdf_os_mode)
                                    && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                                {
                                    self.pdf_flush();
                                }
                            }
                        }
                    }
                    {
                        self.pdf_buf_set(self.pdf_ptr, 208i32);
                        self.pdf_ptr = (self.pdf_ptr).wrapping_add(1i32);
                    }
                }
                {
                    {
                        if (self.pdf_os_mode
                            && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                        {
                            self.pdf_os_get_os_buf(1i32);
                        } else {
                            if ((!self.pdf_os_mode) && (1i32 > self.pdf_buf_size)) {
                                self.overflow(1018i32, pdf_op_buf_size);
                            } else {
                                if ((!self.pdf_os_mode)
                                    && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                                {
                                    self.pdf_flush();
                                }
                            }
                        }
                    }
                    {
                        self.pdf_buf_set(self.pdf_ptr, 212i32);
                        self.pdf_ptr = (self.pdf_ptr).wrapping_add(1i32);
                    }
                }
                {
                    {
                        if (self.pdf_os_mode
                            && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                        {
                            self.pdf_os_get_os_buf(1i32);
                        } else {
                            if ((!self.pdf_os_mode) && (1i32 > self.pdf_buf_size)) {
                                self.overflow(1018i32, pdf_op_buf_size);
                            } else {
                                if ((!self.pdf_os_mode)
                                    && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                                {
                                    self.pdf_flush();
                                }
                            }
                        }
                    }
                    {
                        self.pdf_buf_set(self.pdf_ptr, 197i32);
                        self.pdf_ptr = (self.pdf_ptr).wrapping_add(1i32);
                    }
                }
                {
                    {
                        if (self.pdf_os_mode
                            && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                        {
                            self.pdf_os_get_os_buf(1i32);
                        } else {
                            if ((!self.pdf_os_mode) && (1i32 > self.pdf_buf_size)) {
                                self.overflow(1018i32, pdf_op_buf_size);
                            } else {
                                if ((!self.pdf_os_mode)
                                    && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                                {
                                    self.pdf_flush();
                                }
                            }
                        }
                    }
                    {
                        self.pdf_buf_set(self.pdf_ptr, 216i32);
                        self.pdf_ptr = (self.pdf_ptr).wrapping_add(1i32);
                    }
                }
                {
                    {
                        if (self.pdf_os_mode
                            && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                        {
                            self.pdf_os_get_os_buf(1i32);
                        } else {
                            if ((!self.pdf_os_mode) && (1i32 > self.pdf_buf_size)) {
                                self.overflow(1018i32, pdf_op_buf_size);
                            } else {
                                if ((!self.pdf_os_mode)
                                    && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                                {
                                    self.pdf_flush();
                                }
                            }
                        }
                    }
                    {
                        self.pdf_buf_set(self.pdf_ptr, pdf_new_line_char);
                        self.pdf_ptr = (self.pdf_ptr).wrapping_add(1i32);
                    }
                }
            }
        } else {
            {
                if ((self.fixed_pdf_minor_version
                    != __av_eqtb[crate::ix::U(((29352i32) - 1) as usize)].int())
                    || (self.fixed_pdf_major_version
                        != __av_eqtb[crate::ix::U(((29351i32) - 1) as usize)].int()))
                {
                    self.pdf_error(1028i32, 1029i32);
                }
            }
        }
    }

    /// Checks that we have a name for the generated PDF file and that it's open.
    // §685
    pub fn ensure_pdf_open(&mut self) {
        if (self.output_file_name != 0i32) {
            return;
        }
        if (self.job_name == 0i32) {
            self.open_log_file();
        }
        self.pack_job_name(1030i32);
        if (self.fixed_pdf_draftmode == 0i32) {
            while (!{
                let mut __f0 = ::core::mem::take(&mut self.pdf_file);
                let __r = self.b_open_out(&mut __f0);
                self.pdf_file = __f0;
                __r
            }) {
                self.prompt_file_name(961i32, 1030i32);
            }
        }
        self.output_file_name = {
            let mut __f0 = ::core::mem::take(&mut self.pdf_file);
            let __r = self.b_make_name_string(&mut __f0);
            self.pdf_file = __f0;
            __r
        };
    }

    /// The PDF buffer is flushed by calling `pdf_flush`, which checks the
    /// variable `zip_write_state` and will compress the buffer before flushing if
    /// necessary. We call `pdf_begin_stream` to begin a stream  and `pdf_end_stream`
    /// to finish it. The stream contents will be compressed if compression is turn on.
    // §686
    pub fn pdf_flush(&mut self) {
        let mut saved_pdf_gone: longinteger = 0; // §686
        if (!self.pdf_os_mode) {
            {
                saved_pdf_gone = self.pdf_gone;
                match self.zip_write_state {
                    no_zip => {
                        if (self.pdf_ptr > 0i32) {
                            {
                                if (self.fixed_pdf_draftmode == 0i32) {
                                    self.write_pdf(0i32, (self.pdf_ptr).wrapping_sub(1i32));
                                }
                                self.pdf_gone =
                                    (self.pdf_gone).wrapping_add(((self.pdf_ptr) as i64));
                                self.pdf_last_byte =
                                    self.pdf_buf_get((self.pdf_ptr).wrapping_sub(1i32));
                            }
                        }
                    }
                    zip_writing => {
                        if (self.fixed_pdf_draftmode == 0i32) {
                            self.write_zip(false);
                        }
                    }
                    zip_finish => {
                        if (self.fixed_pdf_draftmode == 0i32) {
                            self.write_zip(true);
                        }
                        self.zip_write_state = no_zip;
                    }
                    _ => {}
                }
                self.pdf_ptr = 0i32;
                if (saved_pdf_gone > self.pdf_gone) {
                    self.pdf_error(1031i32, 1032i32);
                }
            }
        }
    }

    /// The PDF buffer is flushed by calling `pdf_flush`, which checks the
    /// variable `zip_write_state` and will compress the buffer before flushing if
    /// necessary. We call `pdf_begin_stream` to begin a stream  and `pdf_end_stream`
    /// to finish it. The stream contents will be compressed if compression is turn on.
    // §686
    pub fn pdf_begin_stream(&mut self) {
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        {
            self.pdf_print(1033i32);
            {
                {
                    if (self.pdf_os_mode && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                    {
                        self.pdf_os_get_os_buf(1i32);
                    } else {
                        if ((!self.pdf_os_mode) && (1i32 > self.pdf_buf_size)) {
                            self.overflow(1018i32, pdf_op_buf_size);
                        } else {
                            if ((!self.pdf_os_mode)
                                && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                            {
                                self.pdf_flush();
                            }
                        }
                    }
                }
                {
                    self.pdf_buf_set(self.pdf_ptr, pdf_new_line_char);
                    self.pdf_ptr = (self.pdf_ptr).wrapping_add(1i32);
                }
            }
        }
        self.pdf_seek_write_length = true;
        self.pdf_stream_length_offset =
            ((self.pdf_gone).wrapping_add(((self.pdf_ptr) as i64))).wrapping_sub(((11i32) as i64));
        self.pdf_stream_length = ((0i32) as i64);
        self.pdf_last_byte = 0i32;
        if (__av_eqtb[crate::ix::U(((29343i32) - 1) as usize)].int() > 0i32) {
            {
                {
                    self.pdf_print(1034i32);
                    {
                        {
                            if (self.pdf_os_mode
                                && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                            {
                                self.pdf_os_get_os_buf(1i32);
                            } else {
                                if ((!self.pdf_os_mode) && (1i32 > self.pdf_buf_size)) {
                                    self.overflow(1018i32, pdf_op_buf_size);
                                } else {
                                    if ((!self.pdf_os_mode)
                                        && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                                    {
                                        self.pdf_flush();
                                    }
                                }
                            }
                        }
                        {
                            self.pdf_buf_set(self.pdf_ptr, pdf_new_line_char);
                            self.pdf_ptr = (self.pdf_ptr).wrapping_add(1i32);
                        }
                    }
                }
                {
                    self.pdf_print(1035i32);
                    {
                        {
                            if (self.pdf_os_mode
                                && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                            {
                                self.pdf_os_get_os_buf(1i32);
                            } else {
                                if ((!self.pdf_os_mode) && (1i32 > self.pdf_buf_size)) {
                                    self.overflow(1018i32, pdf_op_buf_size);
                                } else {
                                    if ((!self.pdf_os_mode)
                                        && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                                    {
                                        self.pdf_flush();
                                    }
                                }
                            }
                        }
                        {
                            self.pdf_buf_set(self.pdf_ptr, pdf_new_line_char);
                            self.pdf_ptr = (self.pdf_ptr).wrapping_add(1i32);
                        }
                    }
                }
                {
                    self.pdf_print(1036i32);
                    {
                        {
                            if (self.pdf_os_mode
                                && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                            {
                                self.pdf_os_get_os_buf(1i32);
                            } else {
                                if ((!self.pdf_os_mode) && (1i32 > self.pdf_buf_size)) {
                                    self.overflow(1018i32, pdf_op_buf_size);
                                } else {
                                    if ((!self.pdf_os_mode)
                                        && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                                    {
                                        self.pdf_flush();
                                    }
                                }
                            }
                        }
                        {
                            self.pdf_buf_set(self.pdf_ptr, pdf_new_line_char);
                            self.pdf_ptr = (self.pdf_ptr).wrapping_add(1i32);
                        }
                    }
                }
                self.pdf_flush();
                self.zip_write_state = zip_writing;
            }
        } else {
            {
                {
                    self.pdf_print(1035i32);
                    {
                        {
                            if (self.pdf_os_mode
                                && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                            {
                                self.pdf_os_get_os_buf(1i32);
                            } else {
                                if ((!self.pdf_os_mode) && (1i32 > self.pdf_buf_size)) {
                                    self.overflow(1018i32, pdf_op_buf_size);
                                } else {
                                    if ((!self.pdf_os_mode)
                                        && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                                    {
                                        self.pdf_flush();
                                    }
                                }
                            }
                        }
                        {
                            self.pdf_buf_set(self.pdf_ptr, pdf_new_line_char);
                            self.pdf_ptr = (self.pdf_ptr).wrapping_add(1i32);
                        }
                    }
                }
                {
                    self.pdf_print(1036i32);
                    {
                        {
                            if (self.pdf_os_mode
                                && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                            {
                                self.pdf_os_get_os_buf(1i32);
                            } else {
                                if ((!self.pdf_os_mode) && (1i32 > self.pdf_buf_size)) {
                                    self.overflow(1018i32, pdf_op_buf_size);
                                } else {
                                    if ((!self.pdf_os_mode)
                                        && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                                    {
                                        self.pdf_flush();
                                    }
                                }
                            }
                        }
                        {
                            self.pdf_buf_set(self.pdf_ptr, pdf_new_line_char);
                            self.pdf_ptr = (self.pdf_ptr).wrapping_add(1i32);
                        }
                    }
                }
                self.pdf_save_offset = (self.pdf_gone).wrapping_add(((self.pdf_ptr) as i64));
            }
        }
    }

    /// The PDF buffer is flushed by calling `pdf_flush`, which checks the
    /// variable `zip_write_state` and will compress the buffer before flushing if
    /// necessary. We call `pdf_begin_stream` to begin a stream  and `pdf_end_stream`
    /// to finish it. The stream contents will be compressed if compression is turn on.
    // §686
    pub fn pdf_end_stream(&mut self) {
        if (self.zip_write_state == zip_writing) {
            self.zip_write_state = zip_finish;
        } else {
            self.pdf_stream_length = ((self.pdf_gone).wrapping_add(((self.pdf_ptr) as i64)))
                .wrapping_sub(self.pdf_save_offset);
        }
        self.pdf_flush();
        if self.pdf_seek_write_length {
            self.write_stream_length(self.pdf_stream_length, self.pdf_stream_length_offset);
        }
        self.pdf_seek_write_length = false;
        {
            {
                if (self.pdf_os_mode && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size)) {
                    self.pdf_os_get_os_buf(1i32);
                } else {
                    if ((!self.pdf_os_mode) && (1i32 > self.pdf_buf_size)) {
                        self.overflow(1018i32, pdf_op_buf_size);
                    } else {
                        if ((!self.pdf_os_mode)
                            && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                        {
                            self.pdf_flush();
                        }
                    }
                }
            }
            {
                self.pdf_buf_set(self.pdf_ptr, pdf_new_line_char);
                self.pdf_ptr = (self.pdf_ptr).wrapping_add(1i32);
            }
        }
        {
            self.pdf_print(1037i32);
            {
                {
                    if (self.pdf_os_mode && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                    {
                        self.pdf_os_get_os_buf(1i32);
                    } else {
                        if ((!self.pdf_os_mode) && (1i32 > self.pdf_buf_size)) {
                            self.overflow(1018i32, pdf_op_buf_size);
                        } else {
                            if ((!self.pdf_os_mode)
                                && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                            {
                                self.pdf_flush();
                            }
                        }
                    }
                }
                {
                    self.pdf_buf_set(self.pdf_ptr, pdf_new_line_char);
                    self.pdf_ptr = (self.pdf_ptr).wrapping_add(1i32);
                }
            }
        }
        self.pdf_end_obj();
    }

    /// Next subroutines are needed for controlling spacing in PDF page description.
    /// For a given character `c` from a font `f`,
    /// the procedure `adv_char_width` advances `pdf_h`
    /// by {\it about\/} the amount `w`, which is the character width.
    /// But we cannot simply add `w` to `pdf_h`.
    /// Instead we have to bring the required shift into the same raster,
    /// on which also the \.{/Widths} array values,
    /// as they appear in the PDF file, are based.
    /// The `scaled_out` value is the `w` value moved into this raster.
    /// The \.{/Widths} values are used by the PDF reader independently
    /// to update its positions.
    /// So one has to be sure, that calculations are properly synchronized.
    /// Currently the \.{/Widths} array values are output
    /// with one digit after the decimal point,
    /// ...
    // §691
    pub fn adv_char_width(&mut self, mut f: internal_font_number, mut c: eight_bits) {
        let mut w: scaled = 0; // §691
        let mut s_out: scaled = 0; // §691
        let mut s: i32 = 0; // §691
        w = {
            let __s622 = ((*self.width_base.at::<9001>(crate::ix::U((f) as usize))).wrapping_add(
                {
                    let __s621 = ((*self.char_base.at::<9001>(crate::ix::U((f) as usize)))
                        .wrapping_add(self.effective_char(true, f, c)))
                        as usize;
                    (*self.font_info.at::<8000001>(crate::ix::U(__s621)))
                }
                .qqqq_b0(),
            )) as usize;
            (*self.font_info.at::<8000001>(crate::ix::U(__s622)))
        }
        .int();
        if self.isscalable(f) {
            {
                if (self.pdf_cur_Tm_a == 0i32) {
                    {
                        s = self.divide_scaled(
                            w,
                            self.pdf_font_size[crate::ix::U((f) as usize)],
                            4i32,
                        );
                        s_out = self.scaled_out;
                        self.pdf_delta_h = (self.pdf_delta_h).wrapping_add(s_out);
                    }
                } else {
                    {
                        s = {
                            let __a623_0 = self.round_xn_over_d(
                                w,
                                1000i32,
                                (1000i32).wrapping_add(self.pdf_cur_Tm_a),
                            );
                            let __a623_1 = self.pdf_font_size[crate::ix::U((f) as usize)];
                            let __a623_2 = 4i32;
                            self.divide_scaled(__a623_0, __a623_1, __a623_2)
                        };
                        s_out = {
                            let __a624_0 = self.round_xn_over_d(
                                self.pdf_font_size[crate::ix::U((f) as usize)],
                                (s).wrapping_abs(),
                                10000i32,
                            );
                            let __a624_1 = (1000i32).wrapping_add(self.pdf_cur_Tm_a);
                            let __a624_2 = 1000i32;
                            self.round_xn_over_d(__a624_0, __a624_1, __a624_2)
                        };
                        if (s < 0i32) {
                            s_out = (s_out).wrapping_neg();
                        }
                        self.pdf_delta_h = (self.pdf_delta_h).wrapping_add(s_out);
                    }
                }
                self.adv_char_width_s = crate::system::pas_round((((s) as f64) / ((10i32) as f64)));
                self.adv_char_width_s_out = s_out;
            }
        } else {
            self.pdf_delta_h = (self.pdf_delta_h).wrapping_add(self.get_pk_char_width(f, w));
        }
    }

    /// Next subroutines are needed for controlling spacing in PDF page description.
    /// For a given character `c` from a font `f`,
    /// the procedure `adv_char_width` advances `pdf_h`
    /// by {\it about\/} the amount `w`, which is the character width.
    /// But we cannot simply add `w` to `pdf_h`.
    /// Instead we have to bring the required shift into the same raster,
    /// on which also the \.{/Widths} array values,
    /// as they appear in the PDF file, are based.
    /// The `scaled_out` value is the `w` value moved into this raster.
    /// The \.{/Widths} values are used by the PDF reader independently
    /// to update its positions.
    /// So one has to be sure, that calculations are properly synchronized.
    /// Currently the \.{/Widths} array values are output
    /// with one digit after the decimal point,
    /// ...
    // §691
    pub fn pdf_print_real(&mut self, mut m: i32, mut d: i32) {
        if (m < 0i32) {
            {
                {
                    {
                        if (self.pdf_os_mode
                            && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                        {
                            self.pdf_os_get_os_buf(1i32);
                        } else {
                            if ((!self.pdf_os_mode) && (1i32 > self.pdf_buf_size)) {
                                self.overflow(1018i32, pdf_op_buf_size);
                            } else {
                                if ((!self.pdf_os_mode)
                                    && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                                {
                                    self.pdf_flush();
                                }
                            }
                        }
                    }
                    {
                        self.pdf_buf_set(self.pdf_ptr, 45i32);
                        self.pdf_ptr = (self.pdf_ptr).wrapping_add(1i32);
                    }
                }
                m = (m).wrapping_neg();
            }
        }
        self.pdf_print_int(
            (((m).total_div((*self.ten_pow.at::<10>(crate::ix::U((d) as usize))))) as i64),
        );
        m = (m).total_mod((*self.ten_pow.at::<10>(crate::ix::U((d) as usize))));
        if (m > 0i32) {
            {
                {
                    {
                        if (self.pdf_os_mode
                            && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                        {
                            self.pdf_os_get_os_buf(1i32);
                        } else {
                            if ((!self.pdf_os_mode) && (1i32 > self.pdf_buf_size)) {
                                self.overflow(1018i32, pdf_op_buf_size);
                            } else {
                                if ((!self.pdf_os_mode)
                                    && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                                {
                                    self.pdf_flush();
                                }
                            }
                        }
                    }
                    {
                        self.pdf_buf_set(self.pdf_ptr, 46i32);
                        self.pdf_ptr = (self.pdf_ptr).wrapping_add(1i32);
                    }
                }
                d = (d).wrapping_sub(1i32);
                while (m < (*self.ten_pow.at::<10>(crate::ix::U((d) as usize)))) {
                    {
                        {
                            {
                                if (self.pdf_os_mode
                                    && ((1i32).wrapping_add(self.pdf_ptr) > self.pdf_buf_size))
                                {
                                    self.pdf_os_get_os_buf(1i32);
                                } else {
                                    if ((!self.pdf_os_mode) && (1i32 > self.pdf_buf_size)) {
                                        self.overflow(1018i32, pdf_op_buf_size);
                                    } else {
                                        if ((!self.pdf_os_mode)
                                            && ((1i32).wrapping_add(self.pdf_ptr)
                                                > self.pdf_buf_size))
                                        {
                                            self.pdf_flush();
                                        }
                                    }
                                }
                            }
                            {
                                self.pdf_buf_set(self.pdf_ptr, 48i32);
                                self.pdf_ptr = (self.pdf_ptr).wrapping_add(1i32);
                            }
                        }
                        d = (d).wrapping_sub(1i32);
                    }
                }
                while ((m % 10i32) == 0i32) {
                    m = (m / 10i32);
                }
                self.pdf_print_int(((m) as i64));
            }
        }
    }

    /// Next subroutines are needed for controlling spacing in PDF page description.
    /// For a given character `c` from a font `f`,
    /// the procedure `adv_char_width` advances `pdf_h`
    /// by {\it about\/} the amount `w`, which is the character width.
    /// But we cannot simply add `w` to `pdf_h`.
    /// Instead we have to bring the required shift into the same raster,
    /// on which also the \.{/Widths} array values,
    /// as they appear in the PDF file, are based.
    /// The `scaled_out` value is the `w` value moved into this raster.
    /// The \.{/Widths} values are used by the PDF reader independently
    /// to update its positions.
    /// So one has to be sure, that calculations are properly synchronized.
    /// Currently the \.{/Widths} array values are output
    /// with one digit after the decimal point,
    /// ...
    // §691
    pub fn pdf_print_bp(&mut self, mut s: scaled) {
        {
            let __a625_0 = self.divide_scaled(
                s,
                self.one_hundred_bp,
                (self.fixed_decimal_digits).wrapping_add(2i32),
            );
            let __a625_1 = self.fixed_decimal_digits;
            self.pdf_print_real(__a625_0, __a625_1)
        };
    }

    /// Next subroutines are needed for controlling spacing in PDF page description.
    /// For a given character `c` from a font `f`,
    /// the procedure `adv_char_width` advances `pdf_h`
    /// by {\it about\/} the amount `w`, which is the character width.
    /// But we cannot simply add `w` to `pdf_h`.
    /// Instead we have to bring the required shift into the same raster,
    /// on which also the \.{/Widths} array values,
    /// as they appear in the PDF file, are based.
    /// The `scaled_out` value is the `w` value moved into this raster.
    /// The \.{/Widths} values are used by the PDF reader independently
    /// to update its positions.
    /// So one has to be sure, that calculations are properly synchronized.
    /// Currently the \.{/Widths} array values are output
    /// with one digit after the decimal point,
    /// ...
    // §691
    pub fn pdf_print_mag_bp(&mut self, mut s: scaled) {
        #[allow(unused_mut)]
        let mut __av_eqtb = self.eqtb.view::<630192>();
        self.prepare_mag();
        if (__av_eqtb[crate::ix::U(((29294i32) - 1) as usize)].int() != 1000i32) {
            s = self.round_xn_over_d(
                s,
                __av_eqtb[crate::ix::U(((29294i32) - 1) as usize)].int(),
                1000i32,
            );
        }
        self.pdf_print_bp(s);
    }
}
