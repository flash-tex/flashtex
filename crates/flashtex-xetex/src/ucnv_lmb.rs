//! ICU 78.2's LMBCS converters to Unicode, for `crate::ucnv` (issue
//! #2382): ucnv_lmb.cpp's `_LMBCSOpenWorker`, `_LMBCSGetNextUCharWorker`
//! and `_LMBCSToUnicodeWithOffsets`, driven by
//! [`crate::ucnv::to_unicode_with_callback`]. A group byte selects one of
//! ICU's data converters, read with `ucnv_MBCSSimpleGetNextUChar`
//! ([`crate::ucnv_mbcs::simple_get_next`]) or a single-byte table's raw
//! state entry. LMBCS's static data have no `subChar1`, so every error is
//! one U+FFFD.

use crate::ucnv::{to_unicode_with_callback, Pivot, Stateful, Step};
use crate::ucnv_mbcs::Table;

const C0END: u8 = 0x1f;
const C1START: u8 = 0x80;
const HT: u8 = 0x09;
const LF: u8 = 0x0a;
const CR: u8 = 0x0d;
const SYSTEM_RANGE_123: u8 = 0x19;
const GRP_CTRL: u8 = 0x0f;
const CTRL_OFFSET: u8 = 0x20;
const GRP_EXCEPT: usize = 0x00;
const GRP_UNICODE: u8 = 0x14;
const UNICOMPAT_ZERO: u8 = 0xf6;
const DOUBLE_OPT_GROUP_START: u8 = 0x10;
const GRP_LAST: u8 = 0x13;

/// `OptGroupByteToCPName`: the data converter of each group byte.
pub(crate) const GROUP_CONVERTERS: [Option<&str>; GRP_LAST as usize + 1] = [
    Some("lmb-excp"),
    Some("ibm-850"),
    Some("ibm-851"),
    Some("windows-1255"),
    Some("windows-1256"),
    Some("windows-1251"),
    Some("ibm-852"),
    None,
    Some("windows-1254"),
    None,
    None,
    Some("windows-874"),
    None,
    None,
    None,
    None,
    Some("windows-932"),
    Some("windows-949"),
    Some("windows-950"),
    Some("windows-936"),
];

/// What `_LMBCSGetNextUCharWorker` reports besides a code unit.
enum Next {
    Char(u32),
    /// `U_TRUNCATED_CHAR_FOUND`: the rest of the line is consumed.
    Truncated,
    /// `U_INVALID_CHAR_FOUND`: a group byte without a converter.
    Invalid,
}

/// The converter's state: the optimization group, its data converters
/// (loaded on first use; `_LMBCSOpenWorker` has checked that each
/// loads), and `toULength`.
struct Lmbcs {
    opt_group: u8,
    tables: [Option<Option<Table>>; GRP_LAST as usize + 1],
    len: usize,
}

impl Lmbcs {
    fn table(&mut self, group: usize) -> Option<&Table> {
        self.tables[group]
            .get_or_insert_with(|| {
                GROUP_CONVERTERS[group]
                    .and_then(|name| crate::ucnv::data_table(name.as_bytes()).ok())
            })
            .as_ref()
    }

    /// `_LMBCSGetNextUCharWorker` from `src[*s]`.
    fn next(&mut self, src: &[u8], s: &mut usize) -> Next {
        let n = src.len();
        // CHECK_SOURCE_LIMIT
        let fits = |s: usize, index: usize| s + index <= n;
        let cur = src[*s];
        *s += 1;
        if (cur > C0END && cur < C1START)
            || cur == 0
            || cur == HT
            || cur == CR
            || cur == LF
            || cur == SYSTEM_RANGE_123
        {
            return Next::Char(cur as u32);
        }
        if cur == GRP_CTRL {
            // a control character: no optimization group update
            if !fits(*s, 1) {
                *s = n;
                return Next::Truncated;
            }
            let b = src[*s];
            *s += 1;
            // a C0 control below 0x20 wraps, as the C int does in its
            // char16_t
            let u = if b < C1START {
                (b as i32 - CTRL_OFFSET as i32) as u32
            } else {
                b as u32
            };
            return Next::Char(u);
        }
        if cur == GRP_UNICODE {
            // UTF-16BE, 0xf6 xx standing for xx 00
            if !fits(*s, 2) {
                *s = n;
                return Next::Truncated;
            }
            let (mut hi, mut lo) = (src[*s], src[*s + 1]);
            *s += 2;
            if hi == UNICOMPAT_ZERO {
                hi = lo;
                lo = 0;
            }
            return Next::Char(((hi as u32) << 8) | lo as u32);
        }
        if cur <= CTRL_OFFSET {
            // an explicit group byte
            let group = cur;
            if group > GRP_LAST || GROUP_CONVERTERS[group as usize].is_none() {
                return Next::Invalid;
            }
            if group >= DOUBLE_OPT_GROUP_START {
                if !fits(*s, 2) {
                    *s = n;
                    return Next::Truncated;
                }
                let start = *s;
                let len = if src[start] == group {
                    // a doubled group byte: a single byte follows
                    *s += 1;
                    1
                } else {
                    2
                };
                let at = *s;
                *s += len;
                let t = self.table(group as usize).unwrap();
                return Next::Char(crate::ucnv_mbcs::simple_get_next(t, &src[at..at + len]));
            }
            if !fits(*s, 1) {
                *s = n;
                return Next::Truncated;
            }
            let b = src[*s];
            *s += 1;
            if b >= C1START {
                let t = self.table(group as usize).unwrap();
                return Next::Char(t.single_simple_bmp(b) as u32);
            }
            // an explicit group byte and a byte below 0x80: the exceptions
            // table, looked up with the group byte
            let t = self.table(GRP_EXCEPT).unwrap();
            return Next::Char(crate::ucnv_mbcs::simple_get_next(t, &[group, b]));
        }
        // cur >= 0x80: the optimization group is implicit
        let group = self.opt_group;
        let t = self.table(group as usize).unwrap();
        if group >= DOUBLE_OPT_GROUP_START {
            if !t.is_lead_byte(cur) {
                Next::Char(crate::ucnv_mbcs::simple_get_next(t, &[cur]))
            } else {
                if !fits(*s, 1) {
                    *s = n;
                    return Next::Truncated;
                }
                let b = src[*s];
                *s += 1;
                Next::Char(crate::ucnv_mbcs::simple_get_next(t, &[cur, b]))
            }
        } else {
            Next::Char(t.single_simple_bmp(cur) as u32)
        }
    }
}

impl Stateful for Lmbcs {
    fn to_u_length(&mut self) -> &mut usize {
        &mut self.len
    }

    fn step(&mut self, src: &[u8], s: &mut usize, p: &mut Pivot) -> Step {
        while *s < src.len() {
            let save = *s;
            let next = self.next(src, s);
            let savebytes = *s - save;
            match next {
                Next::Char(u) => {
                    // the worker's result as a char16_t
                    let u = u as u16;
                    if u < 0xfffe {
                        p.units.push(u);
                        continue;
                    }
                    // 0xfffe unassigned, 0xffff illegal
                    self.len = savebytes;
                    return Step::Error;
                }
                Next::Invalid => {
                    self.len = savebytes;
                    return Step::Error;
                }
                Next::Truncated => {
                    // kept in toUBytes, without an error
                    self.len = savebytes;
                    return Step::Ok;
                }
            }
        }
        Step::Ok
    }
}

/// The optimization groups of ICU's LMBCS converters (`LMBCS-n`).
pub(crate) fn is_opt_group(n: u8) -> bool {
    matches!(n, 1..=6 | 8 | 11 | 16..=19)
}

/// `_LMBCSOpenWorker`'s loading of every group's data converter.
pub(crate) fn open_check() -> Result<(), i32> {
    for name in GROUP_CONVERTERS.iter().flatten() {
        crate::ucnv::data_table(name.as_bytes())?;
    }
    Ok(())
}

/// A line through ICU's LMBCS converter of optimization group `group`.
pub(crate) fn lmbcs_to_u(group: u8, src: &[u8], p: &mut Pivot) {
    to_unicode_with_callback(
        &mut Lmbcs {
            opt_group: group,
            tables: Default::default(),
            len: 0,
        },
        src,
        p,
    );
}
