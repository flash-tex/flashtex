//! ICU 78.2's UTF-7 and IMAP-mailbox-name converters to Unicode, for
//! `crate::ucnv` (issue #2382): ucnv_u7.cpp's `_UTF7Reset`,
//! `_UTF7ToUnicodeWithOffsets` and `_IMAPToUnicodeWithOffsets`, driven as
//! ucnv.cpp's `_toUnicodeWithCallback` drives a converter over one line
//! with `flush` set and the substitute callback. Both converters' static
//! data have no `subChar1`, so every error is one U+FFFD.

use crate::ucnv::Pivot;

/// `fromBase64`: -1 for a legal character that is not base64 (CR, LF and
/// TAB among the C0 controls), -2 for the minus sign, -3 for an illegal
/// byte.
const FROM_BASE64: [i8; 128] = [
    -3, -3, -3, -3, -3, -3, -3, -3, -3, -1, -1, -3, -3, -1, -3, -3, //
    -3, -3, -3, -3, -3, -3, -3, -3, -3, -3, -3, -3, -3, -3, -3, -3, //
    -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, 62, -1, -2, -1, 63, //
    52, 53, 54, 55, 56, 57, 58, 59, 60, 61, -1, -1, -1, -1, -1, -1, //
    -1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, //
    15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, -1, -3, -1, -1, -1, //
    -1, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, //
    41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, -1, -1, -1, -3, -3,
];

const PLUS: u8 = 43;
const AMPERSAND: u8 = 0x26;

/// `isLegalUTF7`: US-ASCII graphic characters but backslash and tilde,
/// and CR, LF and TAB.
fn is_legal_utf7(c: u8) -> bool {
    (c.wrapping_sub(32) < 94 && c != b'\\') || matches!(c, 13 | 10 | 9)
}

/// `isLegalIMAP`: 0x20..0x7e.
fn is_legal_imap(c: u16) -> bool {
    (0x20..=0x7e).contains(&c)
}

/// `FROM_BASE64_IMAP`: `,` is 63, `/` is not base64.
fn from_base64_imap(c: u8) -> i8 {
    match c {
        b',' => 63,
        b'/' => -1,
        _ => FROM_BASE64[c as usize],
    }
}

/// The converter's to-Unicode state (`toUnicodeStatus`, `toUBytes`,
/// `toULength`) as `_UTF7Reset` leaves it: direct mode.
struct State {
    in_direct_mode: bool,
    base64_counter: i8,
    bits: u16,
    bytes: [u8; 8],
    byte_index: usize,
}

impl State {
    fn reset() -> State {
        State {
            in_direct_mode: true,
            base64_counter: 0,
            bits: 0,
            bytes: [0; 8],
            byte_index: 0,
        }
    }
}

/// What a converter's `toUnicode` returns: success, or an error that the
/// callback handles over the converter's `toULength` bytes.
#[derive(PartialEq, Eq)]
enum Step {
    Ok,
    Error,
}

/// `_UTF7ToUnicodeWithOffsets` over `src[*s..]` (the target never fills:
/// the pivot grows), `flush` set.
fn utf7_step(st: &mut State, src: &[u8], s: &mut usize, p: &mut Pivot) -> Step {
    let mut err = Step::Ok;
    let mut in_direct = st.in_direct_mode;
    let mut counter = st.base64_counter;
    let mut bits = st.bits;
    let mut byte_index = st.byte_index;
    'outer: loop {
        if in_direct {
            // directMode
            byte_index = 0;
            loop {
                if *s >= src.len() {
                    break 'outer;
                }
                let b = src[*s];
                *s += 1;
                if !is_legal_utf7(b) {
                    st.bytes[0] = b;
                    byte_index = 1;
                    err = Step::Error;
                    break 'outer;
                } else if b != PLUS {
                    p.units.push(b as u16);
                } else {
                    // switch to Unicode mode
                    in_direct = false;
                    byte_index = 0;
                    bits = 0;
                    counter = -1;
                    continue 'outer;
                }
            }
        } else {
            // unicodeMode
            while *s < src.len() {
                let b = src[*s];
                *s += 1;
                st.bytes[byte_index] = b;
                byte_index += 1;
                let base64_value = if b >= 126 {
                    -3
                } else {
                    FROM_BASE64[b as usize]
                };
                if base64_value == -3 || base64_value == -1 {
                    in_direct = true;
                    if counter == -1 {
                        // `+` and then something other than base64 or `-`:
                        // the plus sign alone is the illegal sequence
                        *s -= 1;
                        st.bytes[0] = PLUS;
                        byte_index = 1;
                        err = Step::Error;
                        break 'outer;
                    } else if bits != 0 {
                        // an incomplete code unit; the current byte is read
                        // again
                        *s -= 1;
                        byte_index -= 1;
                        err = Step::Error;
                        break 'outer;
                    } else if base64_value == -3 {
                        err = Step::Error;
                        break 'outer;
                    } else {
                        // read the current byte again, in direct mode
                        *s -= 1;
                        continue 'outer;
                    }
                } else if base64_value >= 0 {
                    let v = base64_value as u16;
                    match counter {
                        -1 | 0 => {
                            bits = v;
                            counter = 1;
                        }
                        1 | 3 | 4 | 6 => {
                            bits = (bits << 6) | v;
                            counter += 1;
                        }
                        2 => {
                            p.units.push((bits << 4) | (v >> 2));
                            st.bytes[0] = b;
                            byte_index = 1;
                            bits = v & 3;
                            counter = 3;
                        }
                        5 => {
                            p.units.push((bits << 2) | (v >> 4));
                            st.bytes[0] = b;
                            byte_index = 1;
                            bits = v & 15;
                            counter = 6;
                        }
                        7 => {
                            p.units.push((bits << 6) | v);
                            byte_index = 0;
                            bits = 0;
                            counter = 0;
                        }
                        _ => {}
                    }
                } else {
                    // a minus sign ends the base64 sequence
                    in_direct = true;
                    if counter == -1 {
                        // `+-`
                        p.units.push(PLUS as u16);
                    } else if bits != 0 {
                        err = Step::Error;
                        break 'outer;
                    }
                    continue 'outer;
                }
            }
            break 'outer;
        }
    }
    if err == Step::Ok && *s == src.len() && bits == 0 {
        byte_index = 0;
    }
    st.in_direct_mode = in_direct;
    st.base64_counter = counter;
    st.bits = bits;
    st.byte_index = byte_index;
    err
}

/// `_IMAPToUnicodeWithOffsets` over `src[*s..]`, `flush` set.
fn imap_step(st: &mut State, src: &[u8], s: &mut usize, p: &mut Pivot) -> Step {
    let mut err = Step::Ok;
    let mut in_direct = st.in_direct_mode;
    let mut counter = st.base64_counter;
    let mut bits = st.bits;
    let mut byte_index = st.byte_index;
    'outer: loop {
        if in_direct {
            byte_index = 0;
            loop {
                if *s >= src.len() {
                    break 'outer;
                }
                let b = src[*s];
                *s += 1;
                if !is_legal_imap(b as u16) {
                    st.bytes[0] = b;
                    byte_index = 1;
                    err = Step::Error;
                    break 'outer;
                } else if b != AMPERSAND {
                    p.units.push(b as u16);
                } else {
                    in_direct = false;
                    byte_index = 0;
                    bits = 0;
                    counter = -1;
                    continue 'outer;
                }
            }
        } else {
            while *s < src.len() {
                let b = src[*s];
                *s += 1;
                st.bytes[byte_index] = b;
                byte_index += 1;
                if b > 0x7e {
                    in_direct = true;
                    err = Step::Error;
                    break 'outer;
                }
                let base64_value = from_base64_imap(b);
                if base64_value >= 0 {
                    let v = base64_value as u16;
                    match counter {
                        -1 | 0 => {
                            bits = v;
                            counter = 1;
                        }
                        1 | 3 | 4 | 6 => {
                            bits = (bits << 6) | v;
                            counter += 1;
                        }
                        2 => {
                            // a code unit that is printable ASCII must
                            // not be base64-encoded
                            let c = (bits << 4) | (v >> 2);
                            if is_legal_imap(c) {
                                in_direct = true;
                                err = Step::Error;
                                break 'outer;
                            }
                            p.units.push(c);
                            st.bytes[0] = b;
                            byte_index = 1;
                            bits = v & 3;
                            counter = 3;
                        }
                        5 => {
                            // a code unit that is printable ASCII must
                            // not be base64-encoded
                            let c = (bits << 2) | (v >> 4);
                            if is_legal_imap(c) {
                                in_direct = true;
                                err = Step::Error;
                                break 'outer;
                            }
                            p.units.push(c);
                            st.bytes[0] = b;
                            byte_index = 1;
                            bits = v & 15;
                            counter = 6;
                        }
                        7 => {
                            // a code unit that is printable ASCII must
                            // not be base64-encoded
                            let c = (bits << 6) | v;
                            if is_legal_imap(c) {
                                in_direct = true;
                                err = Step::Error;
                                break 'outer;
                            }
                            p.units.push(c);
                            byte_index = 0;
                            bits = 0;
                            counter = 0;
                        }
                        _ => {}
                    }
                } else if base64_value == -2 {
                    in_direct = true;
                    if counter == -1 {
                        // `&-`
                        p.units.push(AMPERSAND as u16);
                    } else if bits != 0 || !matches!(counter, 0 | 3 | 6) {
                        // an incomplete code unit, or padding that is not
                        // minimal
                        err = Step::Error;
                        break 'outer;
                    }
                    continue 'outer;
                } else {
                    if counter == -1 {
                        // `&` and then something other than base64 or `-`:
                        // both are the illegal sequence
                        st.bytes[0] = AMPERSAND;
                        st.bytes[1] = b;
                        byte_index = 2;
                    }
                    in_direct = true;
                    err = Step::Error;
                    break 'outer;
                }
            }
            break 'outer;
        }
    }
    // a name must end in direct mode
    if err == Step::Ok && !in_direct && byte_index == 0 && *s >= src.len() {
        if counter == -1 {
            st.bytes[0] = AMPERSAND;
            byte_index = 1;
        }
        in_direct = true;
        err = Step::Error;
    }
    st.in_direct_mode = in_direct;
    st.base64_counter = counter;
    st.bits = bits;
    st.byte_index = byte_index;
    err
}

/// `_toUnicodeWithCallback` over a whole line with `flush`, for a
/// converter with no m:n replay, the substitute callback writing one
/// U+FFFD per error (`subChar1` is 0); then the converter is reset.
fn drive(step: fn(&mut State, &[u8], &mut usize, &mut Pivot) -> Step, src: &[u8], p: &mut Pivot) {
    let mut st = State::reset();
    let mut s = 0;
    loop {
        let mut err = step(&mut st, src, &mut s, p);
        let saw_end = err == Step::Ok && s == src.len() && st.byte_index == 0;
        loop {
            if err == Step::Ok {
                if s < src.len() {
                    break;
                } else if st.byte_index == 0 {
                    if !saw_end {
                        break;
                    }
                    return;
                }
                // else the line ends inside a sequence:
                // U_TRUNCATED_CHAR_FOUND, to the callback
            }
            // the callback: `toULength` is cleared, the substitute written
            let len = st.byte_index;
            st.byte_index = 0;
            p.sub(len);
            err = Step::Ok;
        }
    }
}

/// UTF-7 (`version` 0 or 1: they differ from Unicode only) to Unicode.
pub(crate) fn utf7_to_u(src: &[u8], p: &mut Pivot) {
    drive(utf7_step, src, p);
}

/// IMAP-mailbox-name to Unicode.
pub(crate) fn imap_to_u(src: &[u8], p: &mut Pivot) {
    drive(imap_step, src, p);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conv(f: fn(&[u8], &mut Pivot), b: &[u8]) -> Vec<u16> {
        let mut p = Pivot {
            units: Vec::new(),
            sub_char1: 0,
        };
        f(b, &mut p);
        p.units
    }

    #[test]
    fn utf7_reads_as_icu_does() {
        assert_eq!(conv(utf7_to_u, b"a+AOk-b"), [0x61, 0xe9, 0x62]);
        assert_eq!(conv(utf7_to_u, b"+-"), [0x2b]);
        assert_eq!(conv(utf7_to_u, b"+AOkA6Q."), [0xe9, 0xe9, 0x2e]);
        // a backslash is illegal
        assert_eq!(conv(utf7_to_u, b"\\x"), [0xfffd, 0x78]);
        // `+` followed by something else: the plus is the illegal sequence
        assert_eq!(conv(utf7_to_u, b"+!"), [0xfffd, 0x21]);
        // left-over bits: an error, then the minus is absorbed
        assert_eq!(conv(utf7_to_u, b"+B-x"), [0xfffd, 0x78]);
        // incomplete at the end of the line: truncated
        assert_eq!(conv(utf7_to_u, b"+AO"), [0xfffd]);
        // a lone `+` at the end, and base64 with zero bits left over
        assert_eq!(conv(utf7_to_u, b"+"), Vec::<u16>::new());
        assert_eq!(conv(utf7_to_u, b"+AOk"), [0xe9]);
    }

    #[test]
    fn imap_reads_as_icu_does() {
        assert_eq!(conv(imap_to_u, b"a&AOk-b"), [0x61, 0xe9, 0x62]);
        assert_eq!(conv(imap_to_u, b"&-"), [0x26]);
        // a name must end in direct mode: the framework reports the byte
        // left over, then the converter its own end in Unicode mode
        assert_eq!(conv(imap_to_u, b"&AOk"), [0xe9, 0xfffd, 0xfffd]);
        assert_eq!(conv(imap_to_u, b"&"), [0xfffd]);
        // base64 of printable ASCII is illegal
        assert_eq!(conv(imap_to_u, b"&ADA-"), [0xfffd, 0x2d]);
        // `,` is base64 63, `/` is not base64
        assert_eq!(conv(imap_to_u, b"&U,BTFw-"), [0x53f0, 0x5317]);
        assert_eq!(conv(imap_to_u, b"&/"), [0xfffd]);
    }
}
