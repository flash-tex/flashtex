// GENERATED FILE -- DO NOT EDIT.
// Types from WEB's `@<Types in the outer block@>`.
// Regenerate with the command in tools/web2rust/README.md.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]
#![allow(unused_parens, unused_mut, unused_variables, unused_assignments)]
#![allow(unused_imports, unused_labels, while_true)]
#![allow(dead_code, unreachable_code, unused_comparisons, clippy::all)]

use super::consts::*;

/// `--total-division`: integer `div` and `mod` (web2c's C `/` and `%`) by a
/// divisor that is not a constant, as TeX Live's C build computes them on
/// AArch64, the platform of its macOS binaries, where `sdiv` and `msub`
/// never trap: `x div 0` is 0, `x mod 0` is `x`, and the most negative value
/// divided by -1 is itself, remainder 0. C leaves these undefined (on x86-64
/// TeX Live's program dies of SIGFPE); Rust's `/` and `%` would panic.
pub trait TotalDivision: Copy {
    fn total_div(self, y: Self) -> Self;
    fn total_mod(self, y: Self) -> Self;
}
impl TotalDivision for i32 {
    #[inline(always)]
    fn total_div(self, y: i32) -> i32 {
        if y == 0 {
            0
        } else {
            self.wrapping_div(y)
        }
    }
    #[inline(always)]
    fn total_mod(self, y: i32) -> i32 {
        if y == 0 {
            self
        } else {
            self.wrapping_rem(y)
        }
    }
}
impl TotalDivision for i64 {
    #[inline(always)]
    fn total_div(self, y: i64) -> i64 {
        if y == 0 {
            0
        } else {
            self.wrapping_div(y)
        }
    }
    #[inline(always)]
    fn total_mod(self, y: i64) -> i64 {
        if y == 0 {
            self
        } else {
            self.wrapping_rem(y)
        }
    }
}
impl TotalDivision for u8 {
    #[inline(always)]
    fn total_div(self, y: u8) -> u8 {
        if y == 0 {
            0
        } else {
            self / y
        }
    }
    #[inline(always)]
    fn total_mod(self, y: u8) -> u8 {
        if y == 0 {
            self
        } else {
            self % y
        }
    }
}

// §18
pub type ASCII_code = i32;
// §25
pub type eight_bits = i32;
// §25
pub type alpha_file = crate::system::AlphaFile;
// §25
pub type byte_file = crate::system::ByteFile;
// §38
pub type pool_pointer = i32;
// §38
pub type str_number = i32;
// §38
pub type packed_ASCII_code = i32;
// §101
pub type scaled = i32;
// §101
pub type nonnegative_integer = i32;
// §101
pub type small_number = i32;
// §109
pub type glue_ratio = f64;
// §131
pub type quarterword = i32;
// §131
pub type halfword = i32;
// §131
pub type two_choices = i32;
// §131
pub type four_choices = i32;
// §131
/// Bit-packed Pascal record (64 bits). The variant part of the WEB
/// declaration is a real overlay, so the fields alias exactly as they do
/// in `tex.web`.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
#[repr(transparent)]
pub struct two_halves(pub u64);
impl two_halves {
    #[inline(always)]
    pub fn to_bits(&self) -> u64 {
        self.0 as u64
    }
    #[inline(always)]
    pub fn from_bits(v: u64) -> Self {
        two_halves(v as u64)
    }
    #[inline(always)]
    pub fn rh(&self) -> i32 {
        ({
            let k = if cfg!(target_endian = "little") { 0 } else { 4 };
            let p = (&self.0 as *const _ as *const u8).wrapping_add(k) as *const u32; // SAFETY: the field is bytes k..k+4 of this record, which `self` borrows.
            unsafe { p.read_unaligned() }
        }) as i32
    }
    #[inline(always)]
    pub fn set_rh(&mut self, v: i32) {
        let k = if cfg!(target_endian = "little") { 0 } else { 4 };
        let p = (&mut self.0 as *mut _ as *mut u8).wrapping_add(k) as *mut u32; // SAFETY: the field is bytes k..k+4 of this record, which `self` borrows mutably.
        unsafe { p.write_unaligned(v as u32) }
    }
    #[inline(always)]
    pub fn lh(&self) -> i32 {
        ({
            let k = if cfg!(target_endian = "little") { 4 } else { 0 };
            let p = (&self.0 as *const _ as *const u8).wrapping_add(k) as *const u32; // SAFETY: the field is bytes k..k+4 of this record, which `self` borrows.
            unsafe { p.read_unaligned() }
        }) as i32
    }
    #[inline(always)]
    pub fn set_lh(&mut self, v: i32) {
        let k = if cfg!(target_endian = "little") { 4 } else { 0 };
        let p = (&mut self.0 as *mut _ as *mut u8).wrapping_add(k) as *mut u32; // SAFETY: the field is bytes k..k+4 of this record, which `self` borrows mutably.
        unsafe { p.write_unaligned(v as u32) }
    }
    #[inline(always)]
    pub fn b1(&self) -> i32 {
        ({
            let k = if cfg!(target_endian = "little") { 4 } else { 2 };
            let p = (&self.0 as *const _ as *const u8).wrapping_add(k) as *const u16; // SAFETY: the field is bytes k..k+2 of this record, which `self` borrows.
            unsafe { p.read_unaligned() }
        }) as i32
    }
    #[inline(always)]
    pub fn set_b1(&mut self, v: i32) {
        let k = if cfg!(target_endian = "little") { 4 } else { 2 };
        let p = (&mut self.0 as *mut _ as *mut u8).wrapping_add(k) as *mut u16; // SAFETY: the field is bytes k..k+2 of this record, which `self` borrows mutably.
        unsafe { p.write_unaligned(v as u16) }
    }
    #[inline(always)]
    pub fn b0(&self) -> i32 {
        ({
            let k = if cfg!(target_endian = "little") { 6 } else { 0 };
            let p = (&self.0 as *const _ as *const u8).wrapping_add(k) as *const u16; // SAFETY: the field is bytes k..k+2 of this record, which `self` borrows.
            unsafe { p.read_unaligned() }
        }) as i32
    }
    #[inline(always)]
    pub fn set_b0(&mut self, v: i32) {
        let k = if cfg!(target_endian = "little") { 6 } else { 0 };
        let p = (&mut self.0 as *mut _ as *mut u8).wrapping_add(k) as *mut u16; // SAFETY: the field is bytes k..k+2 of this record, which `self` borrows mutably.
        unsafe { p.write_unaligned(v as u16) }
    }
}
// §131
/// Bit-packed Pascal record (32 bits). The variant part of the WEB
/// declaration is a real overlay, so the fields alias exactly as they do
/// in `tex.web`.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
#[repr(transparent)]
pub struct four_quarters(pub u32);
impl four_quarters {
    #[inline(always)]
    pub fn to_bits(&self) -> u64 {
        self.0 as u64
    }
    #[inline(always)]
    pub fn from_bits(v: u64) -> Self {
        four_quarters(v as u32)
    }
    #[inline(always)]
    pub fn b0(&self) -> i32 {
        ({
            let k = if cfg!(target_endian = "little") { 0 } else { 3 };
            let p = (&self.0 as *const _ as *const u8).wrapping_add(k) as *const u8; // SAFETY: the field is bytes k..k+1 of this record, which `self` borrows.
            unsafe { p.read_unaligned() }
        }) as i32
    }
    #[inline(always)]
    pub fn set_b0(&mut self, v: i32) {
        let k = if cfg!(target_endian = "little") { 0 } else { 3 };
        let p = (&mut self.0 as *mut _ as *mut u8).wrapping_add(k) as *mut u8; // SAFETY: the field is bytes k..k+1 of this record, which `self` borrows mutably.
        unsafe { p.write_unaligned(v as u8) }
    }
    #[inline(always)]
    pub fn b1(&self) -> i32 {
        ({
            let k = if cfg!(target_endian = "little") { 1 } else { 2 };
            let p = (&self.0 as *const _ as *const u8).wrapping_add(k) as *const u8; // SAFETY: the field is bytes k..k+1 of this record, which `self` borrows.
            unsafe { p.read_unaligned() }
        }) as i32
    }
    #[inline(always)]
    pub fn set_b1(&mut self, v: i32) {
        let k = if cfg!(target_endian = "little") { 1 } else { 2 };
        let p = (&mut self.0 as *mut _ as *mut u8).wrapping_add(k) as *mut u8; // SAFETY: the field is bytes k..k+1 of this record, which `self` borrows mutably.
        unsafe { p.write_unaligned(v as u8) }
    }
    #[inline(always)]
    pub fn b2(&self) -> i32 {
        ({
            let k = if cfg!(target_endian = "little") { 2 } else { 1 };
            let p = (&self.0 as *const _ as *const u8).wrapping_add(k) as *const u8; // SAFETY: the field is bytes k..k+1 of this record, which `self` borrows.
            unsafe { p.read_unaligned() }
        }) as i32
    }
    #[inline(always)]
    pub fn set_b2(&mut self, v: i32) {
        let k = if cfg!(target_endian = "little") { 2 } else { 1 };
        let p = (&mut self.0 as *mut _ as *mut u8).wrapping_add(k) as *mut u8; // SAFETY: the field is bytes k..k+1 of this record, which `self` borrows mutably.
        unsafe { p.write_unaligned(v as u8) }
    }
    #[inline(always)]
    pub fn b3(&self) -> i32 {
        ({
            let k = if cfg!(target_endian = "little") { 3 } else { 0 };
            let p = (&self.0 as *const _ as *const u8).wrapping_add(k) as *const u8; // SAFETY: the field is bytes k..k+1 of this record, which `self` borrows.
            unsafe { p.read_unaligned() }
        }) as i32
    }
    #[inline(always)]
    pub fn set_b3(&mut self, v: i32) {
        let k = if cfg!(target_endian = "little") { 3 } else { 0 };
        let p = (&mut self.0 as *mut _ as *mut u8).wrapping_add(k) as *mut u8; // SAFETY: the field is bytes k..k+1 of this record, which `self` borrows mutably.
        unsafe { p.write_unaligned(v as u8) }
    }
}
// §131
/// Bit-packed Pascal record (64 bits). The variant part of the WEB
/// declaration is a real overlay, so the fields alias exactly as they do
/// in `tex.web`.
///
/// A 64-bit `real` member is stored with its bits rotated by 32, so that
/// its sign and exponent land where an overlapping `integer` member reads
/// them. tex.web §186 is marked `@^system dependencies@>` and assumes a
/// nonzero real has absolute value 2^20 or more when taken as an integer,
/// which holds for a 32-bit real; the rotation makes it hold for a 64-bit
/// one. Representation only (DESIGN.md §4.2). With
/// `--scalar glue_ratio=f32` the question does not arise.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
#[repr(transparent)]
pub struct memory_word(pub u64);
impl memory_word {
    #[inline(always)]
    pub fn to_bits(&self) -> u64 {
        self.0 as u64
    }
    #[inline(always)]
    pub fn from_bits(v: u64) -> Self {
        memory_word(v as u64)
    }
    #[inline(always)]
    pub fn int(&self) -> i32 {
        ({
            let k = if cfg!(target_endian = "little") { 0 } else { 4 };
            let p = (&self.0 as *const _ as *const u8).wrapping_add(k) as *const u32; // SAFETY: the field is bytes k..k+4 of this record, which `self` borrows.
            unsafe { p.read_unaligned() }
        }) as i32
    }
    #[inline(always)]
    pub fn set_int(&mut self, v: i32) {
        let k = if cfg!(target_endian = "little") { 0 } else { 4 };
        let p = (&mut self.0 as *mut _ as *mut u8).wrapping_add(k) as *mut u32; // SAFETY: the field is bytes k..k+4 of this record, which `self` borrows mutably.
        unsafe { p.write_unaligned(v as u32) }
    }
    #[inline(always)]
    pub fn gr(&self) -> f64 {
        f64::from_bits((self.0 as u64).rotate_left(32))
    }
    #[inline(always)]
    pub fn set_gr(&mut self, v: f64) {
        self.0 = v.to_bits().rotate_right(32) as u64;
    }
    #[inline(always)]
    pub fn hh_rh(&self) -> i32 {
        ({
            let k = if cfg!(target_endian = "little") { 0 } else { 4 };
            let p = (&self.0 as *const _ as *const u8).wrapping_add(k) as *const u32; // SAFETY: the field is bytes k..k+4 of this record, which `self` borrows.
            unsafe { p.read_unaligned() }
        }) as i32
    }
    #[inline(always)]
    pub fn set_hh_rh(&mut self, v: i32) {
        let k = if cfg!(target_endian = "little") { 0 } else { 4 };
        let p = (&mut self.0 as *mut _ as *mut u8).wrapping_add(k) as *mut u32; // SAFETY: the field is bytes k..k+4 of this record, which `self` borrows mutably.
        unsafe { p.write_unaligned(v as u32) }
    }
    #[inline(always)]
    pub fn hh_lh(&self) -> i32 {
        ({
            let k = if cfg!(target_endian = "little") { 4 } else { 0 };
            let p = (&self.0 as *const _ as *const u8).wrapping_add(k) as *const u32; // SAFETY: the field is bytes k..k+4 of this record, which `self` borrows.
            unsafe { p.read_unaligned() }
        }) as i32
    }
    #[inline(always)]
    pub fn set_hh_lh(&mut self, v: i32) {
        let k = if cfg!(target_endian = "little") { 4 } else { 0 };
        let p = (&mut self.0 as *mut _ as *mut u8).wrapping_add(k) as *mut u32; // SAFETY: the field is bytes k..k+4 of this record, which `self` borrows mutably.
        unsafe { p.write_unaligned(v as u32) }
    }
    #[inline(always)]
    pub fn hh_b1(&self) -> i32 {
        ({
            let k = if cfg!(target_endian = "little") { 4 } else { 2 };
            let p = (&self.0 as *const _ as *const u8).wrapping_add(k) as *const u16; // SAFETY: the field is bytes k..k+2 of this record, which `self` borrows.
            unsafe { p.read_unaligned() }
        }) as i32
    }
    #[inline(always)]
    pub fn set_hh_b1(&mut self, v: i32) {
        let k = if cfg!(target_endian = "little") { 4 } else { 2 };
        let p = (&mut self.0 as *mut _ as *mut u8).wrapping_add(k) as *mut u16; // SAFETY: the field is bytes k..k+2 of this record, which `self` borrows mutably.
        unsafe { p.write_unaligned(v as u16) }
    }
    #[inline(always)]
    pub fn hh_b0(&self) -> i32 {
        ({
            let k = if cfg!(target_endian = "little") { 6 } else { 0 };
            let p = (&self.0 as *const _ as *const u8).wrapping_add(k) as *const u16; // SAFETY: the field is bytes k..k+2 of this record, which `self` borrows.
            unsafe { p.read_unaligned() }
        }) as i32
    }
    #[inline(always)]
    pub fn set_hh_b0(&mut self, v: i32) {
        let k = if cfg!(target_endian = "little") { 6 } else { 0 };
        let p = (&mut self.0 as *mut _ as *mut u8).wrapping_add(k) as *mut u16; // SAFETY: the field is bytes k..k+2 of this record, which `self` borrows mutably.
        unsafe { p.write_unaligned(v as u16) }
    }
    #[inline(always)]
    pub fn qqqq_b0(&self) -> i32 {
        ({
            let k = if cfg!(target_endian = "little") { 0 } else { 7 };
            let p = (&self.0 as *const _ as *const u8).wrapping_add(k) as *const u8; // SAFETY: the field is bytes k..k+1 of this record, which `self` borrows.
            unsafe { p.read_unaligned() }
        }) as i32
    }
    #[inline(always)]
    pub fn set_qqqq_b0(&mut self, v: i32) {
        let k = if cfg!(target_endian = "little") { 0 } else { 7 };
        let p = (&mut self.0 as *mut _ as *mut u8).wrapping_add(k) as *mut u8; // SAFETY: the field is bytes k..k+1 of this record, which `self` borrows mutably.
        unsafe { p.write_unaligned(v as u8) }
    }
    #[inline(always)]
    pub fn qqqq_b1(&self) -> i32 {
        ({
            let k = if cfg!(target_endian = "little") { 1 } else { 6 };
            let p = (&self.0 as *const _ as *const u8).wrapping_add(k) as *const u8; // SAFETY: the field is bytes k..k+1 of this record, which `self` borrows.
            unsafe { p.read_unaligned() }
        }) as i32
    }
    #[inline(always)]
    pub fn set_qqqq_b1(&mut self, v: i32) {
        let k = if cfg!(target_endian = "little") { 1 } else { 6 };
        let p = (&mut self.0 as *mut _ as *mut u8).wrapping_add(k) as *mut u8; // SAFETY: the field is bytes k..k+1 of this record, which `self` borrows mutably.
        unsafe { p.write_unaligned(v as u8) }
    }
    #[inline(always)]
    pub fn qqqq_b2(&self) -> i32 {
        ({
            let k = if cfg!(target_endian = "little") { 2 } else { 5 };
            let p = (&self.0 as *const _ as *const u8).wrapping_add(k) as *const u8; // SAFETY: the field is bytes k..k+1 of this record, which `self` borrows.
            unsafe { p.read_unaligned() }
        }) as i32
    }
    #[inline(always)]
    pub fn set_qqqq_b2(&mut self, v: i32) {
        let k = if cfg!(target_endian = "little") { 2 } else { 5 };
        let p = (&mut self.0 as *mut _ as *mut u8).wrapping_add(k) as *mut u8; // SAFETY: the field is bytes k..k+1 of this record, which `self` borrows mutably.
        unsafe { p.write_unaligned(v as u8) }
    }
    #[inline(always)]
    pub fn qqqq_b3(&self) -> i32 {
        ({
            let k = if cfg!(target_endian = "little") { 3 } else { 4 };
            let p = (&self.0 as *const _ as *const u8).wrapping_add(k) as *const u8; // SAFETY: the field is bytes k..k+1 of this record, which `self` borrows.
            unsafe { p.read_unaligned() }
        }) as i32
    }
    #[inline(always)]
    pub fn set_qqqq_b3(&mut self, v: i32) {
        let k = if cfg!(target_endian = "little") { 3 } else { 4 };
        let p = (&mut self.0 as *mut _ as *mut u8).wrapping_add(k) as *mut u8; // SAFETY: the field is bytes k..k+1 of this record, which `self` borrows mutably.
        unsafe { p.write_unaligned(v as u8) }
    }
    #[inline(always)]
    pub fn hh(&self) -> two_halves {
        two_halves(((self.0 >> 0) & (18446744073709551615 as u64)) as u64)
    }
    #[inline(always)]
    pub fn set_hh(&mut self, v: two_halves) {
        self.0 = (self.0 & !((18446744073709551615 as u64) << 0))
            | (((v.0 as u64) & (18446744073709551615 as u64)) << 0);
    }
    #[inline(always)]
    pub fn qqqq(&self) -> four_quarters {
        four_quarters(((self.0 >> 0) & (4294967295 as u64)) as u32)
    }
    #[inline(always)]
    pub fn set_qqqq(&mut self, v: four_quarters) {
        let k = if cfg!(target_endian = "little") { 0 } else { 4 };
        let p = (&mut self.0 as *mut _ as *mut u8).wrapping_add(k) as *mut u32; // SAFETY: the field is bytes k..k+4 of this record, which `self` borrows mutably.
        unsafe { p.write_unaligned(v.0 as u32) }
    }
}
// §131
pub type word_file = crate::system::WordFile;
// §168
pub type glue_ord = i32;
// §230
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct list_state_record {
    pub mode_field: i32,
    pub head_field: halfword,
    pub tail_field: halfword,
    pub eTeX_aux_field: halfword,
    pub pg_field: i32,
    pub ml_field: i32,
    pub aux_field: memory_word,
}
// §291
pub type group_code = i32;
// §322
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct in_state_record {
    pub state_field: quarterword,
    pub index_field: quarterword,
    pub start_field: halfword,
    pub loc_field: halfword,
    pub limit_field: halfword,
    pub name_field: halfword,
    pub synctex_tag_field: i32,
    pub synctex_node_tag_field: i32,
}
// §575
pub type internal_font_number = i32;
// §575
pub type font_index = i32;
// §622
pub type dvi_index = i32;
// §695
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct obj_entry {
    pub int0: i32,
    pub int1: i32,
    pub int2: longinteger,
    pub int3: i32,
    pub int4: i32,
}
// §708
pub type char_used_array = [eight_bits; 32];
// §708
pub type char_map_array = [eight_bits; 33];
// §708
pub type fm_entry_ptr = i32;
// §723
pub type vf_stack_index = i32;
// §723
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct vf_stack_record {
    pub stack_h: scaled,
    pub stack_v: scaled,
    pub stack_w: scaled,
    pub stack_x: scaled,
    pub stack_y: scaled,
    pub stack_z: scaled,
}
// §1098
pub type trie_pointer = i32;
// §1103
pub type hyph_pointer = i32;
// §1628
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct dest_name_entry {
    pub objname: str_number,
    pub objnum: i32,
}
// §1633
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct pdf_link_stack_record {
    pub nesting_level: i32,
    pub link_node: halfword,
    pub ref_link_node: halfword,
}
// §1679
pub type save_pointer = i32;
// §1887
pub type longinteger = i64;
