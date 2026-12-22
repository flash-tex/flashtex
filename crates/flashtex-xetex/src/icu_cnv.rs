//! The ICU converters `\XeTeXinputencoding` and `\XeTeXdefaultencoding`
//! name (XeTeX_ext.c's `getencodingmodeandinfo` and `setinputfileencoding`
//! open them with `ucnv_open`): ICU's matching of converter names, and the
//! converters TeX documents use: UTF-8, single-byte ones, the multi-byte
//! ones of [`crate::icu_mbcs`] and the ISO-2022 ones of
//! [`crate::icu_iso2022`]. Their aliases are every alias ICU 78 lists for
//! those converters (`uconv -l`) less one that opens another converter
//! (`ibm-943`); `KSC_5601` and `KS_C_5601-1987`, listed for EUC-KR too,
//! open windows-949.
//!
//! The single-byte tables are the Unicode mapping tables (as Python's
//! codecs have them), with the bytes those leave undefined mapped to the
//! C1 control of the same value, as ICU's `ibm-5346`..`ibm-5348` tables do
//! (measured: TeX Live 2026's xetex reads 0x81 in windows-1252 as U+0081).
//! Each alias here was checked against that xetex: it opens a converter.

use crate::{icu_iso2022, icu_mbcs};

/// An ICU converter (an index into [`CONVERTERS`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cnv {
    /// ICU's UTF-8: an ill-formed sequence is U+FFFD for each maximal
    /// subpart (Unicode's recommended practice, which ICU follows).
    Utf8,
    /// A single-byte converter: bytes 0x80..0xFF as the table says, the
    /// others as themselves (ASCII); 0xFFFD where ICU substitutes.
    Sbcs(&'static [u16; 128]),
    /// A multi-byte converter ([`crate::icu_mbcs`]).
    Mbcs(&'static crate::icu_mbcs::Mbcs),
    /// An ISO-2022 converter ([`crate::icu_iso2022`]): it reads a line at
    /// a time.
    Iso2022(&'static crate::icu_iso2022::Iso2022),
}

const ISO_8859_1: [u16; 128] = [
    0x0080, 0x0081, 0x0082, 0x0083, 0x0084, 0x0085, 0x0086, 0x0087, 0x0088, 0x0089, 0x008A, 0x008B,
    0x008C, 0x008D, 0x008E, 0x008F, 0x0090, 0x0091, 0x0092, 0x0093, 0x0094, 0x0095, 0x0096, 0x0097,
    0x0098, 0x0099, 0x009A, 0x009B, 0x009C, 0x009D, 0x009E, 0x009F, 0x00A0, 0x00A1, 0x00A2, 0x00A3,
    0x00A4, 0x00A5, 0x00A6, 0x00A7, 0x00A8, 0x00A9, 0x00AA, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x00AF,
    0x00B0, 0x00B1, 0x00B2, 0x00B3, 0x00B4, 0x00B5, 0x00B6, 0x00B7, 0x00B8, 0x00B9, 0x00BA, 0x00BB,
    0x00BC, 0x00BD, 0x00BE, 0x00BF, 0x00C0, 0x00C1, 0x00C2, 0x00C3, 0x00C4, 0x00C5, 0x00C6, 0x00C7,
    0x00C8, 0x00C9, 0x00CA, 0x00CB, 0x00CC, 0x00CD, 0x00CE, 0x00CF, 0x00D0, 0x00D1, 0x00D2, 0x00D3,
    0x00D4, 0x00D5, 0x00D6, 0x00D7, 0x00D8, 0x00D9, 0x00DA, 0x00DB, 0x00DC, 0x00DD, 0x00DE, 0x00DF,
    0x00E0, 0x00E1, 0x00E2, 0x00E3, 0x00E4, 0x00E5, 0x00E6, 0x00E7, 0x00E8, 0x00E9, 0x00EA, 0x00EB,
    0x00EC, 0x00ED, 0x00EE, 0x00EF, 0x00F0, 0x00F1, 0x00F2, 0x00F3, 0x00F4, 0x00F5, 0x00F6, 0x00F7,
    0x00F8, 0x00F9, 0x00FA, 0x00FB, 0x00FC, 0x00FD, 0x00FE, 0x00FF,
];

const US_ASCII: [u16; 128] = [
    0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD,
    0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD,
    0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD,
    0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD,
    0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD,
    0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD,
    0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD,
    0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD,
    0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD,
    0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD,
    0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD, 0xFFFD,
];

const WINDOWS_1252: [u16; 128] = [
    0x20AC, 0x0081, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039,
    0x0152, 0x008D, 0x017D, 0x008F, 0x0090, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x009D, 0x017E, 0x0178, 0x00A0, 0x00A1, 0x00A2, 0x00A3,
    0x00A4, 0x00A5, 0x00A6, 0x00A7, 0x00A8, 0x00A9, 0x00AA, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x00AF,
    0x00B0, 0x00B1, 0x00B2, 0x00B3, 0x00B4, 0x00B5, 0x00B6, 0x00B7, 0x00B8, 0x00B9, 0x00BA, 0x00BB,
    0x00BC, 0x00BD, 0x00BE, 0x00BF, 0x00C0, 0x00C1, 0x00C2, 0x00C3, 0x00C4, 0x00C5, 0x00C6, 0x00C7,
    0x00C8, 0x00C9, 0x00CA, 0x00CB, 0x00CC, 0x00CD, 0x00CE, 0x00CF, 0x00D0, 0x00D1, 0x00D2, 0x00D3,
    0x00D4, 0x00D5, 0x00D6, 0x00D7, 0x00D8, 0x00D9, 0x00DA, 0x00DB, 0x00DC, 0x00DD, 0x00DE, 0x00DF,
    0x00E0, 0x00E1, 0x00E2, 0x00E3, 0x00E4, 0x00E5, 0x00E6, 0x00E7, 0x00E8, 0x00E9, 0x00EA, 0x00EB,
    0x00EC, 0x00ED, 0x00EE, 0x00EF, 0x00F0, 0x00F1, 0x00F2, 0x00F3, 0x00F4, 0x00F5, 0x00F6, 0x00F7,
    0x00F8, 0x00F9, 0x00FA, 0x00FB, 0x00FC, 0x00FD, 0x00FE, 0x00FF,
];

const WINDOWS_1251: [u16; 128] = [
    0x0402, 0x0403, 0x201A, 0x0453, 0x201E, 0x2026, 0x2020, 0x2021, 0x20AC, 0x2030, 0x0409, 0x2039,
    0x040A, 0x040C, 0x040B, 0x040F, 0x0452, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x0098, 0x2122, 0x0459, 0x203A, 0x045A, 0x045C, 0x045B, 0x045F, 0x00A0, 0x040E, 0x045E, 0x0408,
    0x00A4, 0x0490, 0x00A6, 0x00A7, 0x0401, 0x00A9, 0x0404, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x0407,
    0x00B0, 0x00B1, 0x0406, 0x0456, 0x0491, 0x00B5, 0x00B6, 0x00B7, 0x0451, 0x2116, 0x0454, 0x00BB,
    0x0458, 0x0405, 0x0455, 0x0457, 0x0410, 0x0411, 0x0412, 0x0413, 0x0414, 0x0415, 0x0416, 0x0417,
    0x0418, 0x0419, 0x041A, 0x041B, 0x041C, 0x041D, 0x041E, 0x041F, 0x0420, 0x0421, 0x0422, 0x0423,
    0x0424, 0x0425, 0x0426, 0x0427, 0x0428, 0x0429, 0x042A, 0x042B, 0x042C, 0x042D, 0x042E, 0x042F,
    0x0430, 0x0431, 0x0432, 0x0433, 0x0434, 0x0435, 0x0436, 0x0437, 0x0438, 0x0439, 0x043A, 0x043B,
    0x043C, 0x043D, 0x043E, 0x043F, 0x0440, 0x0441, 0x0442, 0x0443, 0x0444, 0x0445, 0x0446, 0x0447,
    0x0448, 0x0449, 0x044A, 0x044B, 0x044C, 0x044D, 0x044E, 0x044F,
];

const WINDOWS_1250: [u16; 128] = [
    0x20AC, 0x0081, 0x201A, 0x0083, 0x201E, 0x2026, 0x2020, 0x2021, 0x0088, 0x2030, 0x0160, 0x2039,
    0x015A, 0x0164, 0x017D, 0x0179, 0x0090, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x0098, 0x2122, 0x0161, 0x203A, 0x015B, 0x0165, 0x017E, 0x017A, 0x00A0, 0x02C7, 0x02D8, 0x0141,
    0x00A4, 0x0104, 0x00A6, 0x00A7, 0x00A8, 0x00A9, 0x015E, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x017B,
    0x00B0, 0x00B1, 0x02DB, 0x0142, 0x00B4, 0x00B5, 0x00B6, 0x00B7, 0x00B8, 0x0105, 0x015F, 0x00BB,
    0x013D, 0x02DD, 0x013E, 0x017C, 0x0154, 0x00C1, 0x00C2, 0x0102, 0x00C4, 0x0139, 0x0106, 0x00C7,
    0x010C, 0x00C9, 0x0118, 0x00CB, 0x011A, 0x00CD, 0x00CE, 0x010E, 0x0110, 0x0143, 0x0147, 0x00D3,
    0x00D4, 0x0150, 0x00D6, 0x00D7, 0x0158, 0x016E, 0x00DA, 0x0170, 0x00DC, 0x00DD, 0x0162, 0x00DF,
    0x0155, 0x00E1, 0x00E2, 0x0103, 0x00E4, 0x013A, 0x0107, 0x00E7, 0x010D, 0x00E9, 0x0119, 0x00EB,
    0x011B, 0x00ED, 0x00EE, 0x010F, 0x0111, 0x0144, 0x0148, 0x00F3, 0x00F4, 0x0151, 0x00F6, 0x00F7,
    0x0159, 0x016F, 0x00FA, 0x0171, 0x00FC, 0x00FD, 0x0163, 0x02D9,
];

const KOI8_R: [u16; 128] = [
    0x2500, 0x2502, 0x250C, 0x2510, 0x2514, 0x2518, 0x251C, 0x2524, 0x252C, 0x2534, 0x253C, 0x2580,
    0x2584, 0x2588, 0x258C, 0x2590, 0x2591, 0x2592, 0x2593, 0x2320, 0x25A0, 0x2219, 0x221A, 0x2248,
    0x2264, 0x2265, 0x00A0, 0x2321, 0x00B0, 0x00B2, 0x00B7, 0x00F7, 0x2550, 0x2551, 0x2552, 0x0451,
    0x2553, 0x2554, 0x2555, 0x2556, 0x2557, 0x2558, 0x2559, 0x255A, 0x255B, 0x255C, 0x255D, 0x255E,
    0x255F, 0x2560, 0x2561, 0x0401, 0x2562, 0x2563, 0x2564, 0x2565, 0x2566, 0x2567, 0x2568, 0x2569,
    0x256A, 0x256B, 0x256C, 0x00A9, 0x044E, 0x0430, 0x0431, 0x0446, 0x0434, 0x0435, 0x0444, 0x0433,
    0x0445, 0x0438, 0x0439, 0x043A, 0x043B, 0x043C, 0x043D, 0x043E, 0x043F, 0x044F, 0x0440, 0x0441,
    0x0442, 0x0443, 0x0436, 0x0432, 0x044C, 0x044B, 0x0437, 0x0448, 0x044D, 0x0449, 0x0447, 0x044A,
    0x042E, 0x0410, 0x0411, 0x0426, 0x0414, 0x0415, 0x0424, 0x0413, 0x0425, 0x0418, 0x0419, 0x041A,
    0x041B, 0x041C, 0x041D, 0x041E, 0x041F, 0x042F, 0x0420, 0x0421, 0x0422, 0x0423, 0x0416, 0x0412,
    0x042C, 0x042B, 0x0417, 0x0428, 0x042D, 0x0429, 0x0427, 0x042A,
];

const ISO_8859_2: [u16; 128] = [
    0x0080, 0x0081, 0x0082, 0x0083, 0x0084, 0x0085, 0x0086, 0x0087, 0x0088, 0x0089, 0x008A, 0x008B,
    0x008C, 0x008D, 0x008E, 0x008F, 0x0090, 0x0091, 0x0092, 0x0093, 0x0094, 0x0095, 0x0096, 0x0097,
    0x0098, 0x0099, 0x009A, 0x009B, 0x009C, 0x009D, 0x009E, 0x009F, 0x00A0, 0x0104, 0x02D8, 0x0141,
    0x00A4, 0x013D, 0x015A, 0x00A7, 0x00A8, 0x0160, 0x015E, 0x0164, 0x0179, 0x00AD, 0x017D, 0x017B,
    0x00B0, 0x0105, 0x02DB, 0x0142, 0x00B4, 0x013E, 0x015B, 0x02C7, 0x00B8, 0x0161, 0x015F, 0x0165,
    0x017A, 0x02DD, 0x017E, 0x017C, 0x0154, 0x00C1, 0x00C2, 0x0102, 0x00C4, 0x0139, 0x0106, 0x00C7,
    0x010C, 0x00C9, 0x0118, 0x00CB, 0x011A, 0x00CD, 0x00CE, 0x010E, 0x0110, 0x0143, 0x0147, 0x00D3,
    0x00D4, 0x0150, 0x00D6, 0x00D7, 0x0158, 0x016E, 0x00DA, 0x0170, 0x00DC, 0x00DD, 0x0162, 0x00DF,
    0x0155, 0x00E1, 0x00E2, 0x0103, 0x00E4, 0x013A, 0x0107, 0x00E7, 0x010D, 0x00E9, 0x0119, 0x00EB,
    0x011B, 0x00ED, 0x00EE, 0x010F, 0x0111, 0x0144, 0x0148, 0x00F3, 0x00F4, 0x0151, 0x00F6, 0x00F7,
    0x0159, 0x016F, 0x00FA, 0x0171, 0x00FC, 0x00FD, 0x0163, 0x02D9,
];

const ISO_8859_5: [u16; 128] = [
    0x0080, 0x0081, 0x0082, 0x0083, 0x0084, 0x0085, 0x0086, 0x0087, 0x0088, 0x0089, 0x008A, 0x008B,
    0x008C, 0x008D, 0x008E, 0x008F, 0x0090, 0x0091, 0x0092, 0x0093, 0x0094, 0x0095, 0x0096, 0x0097,
    0x0098, 0x0099, 0x009A, 0x009B, 0x009C, 0x009D, 0x009E, 0x009F, 0x00A0, 0x0401, 0x0402, 0x0403,
    0x0404, 0x0405, 0x0406, 0x0407, 0x0408, 0x0409, 0x040A, 0x040B, 0x040C, 0x00AD, 0x040E, 0x040F,
    0x0410, 0x0411, 0x0412, 0x0413, 0x0414, 0x0415, 0x0416, 0x0417, 0x0418, 0x0419, 0x041A, 0x041B,
    0x041C, 0x041D, 0x041E, 0x041F, 0x0420, 0x0421, 0x0422, 0x0423, 0x0424, 0x0425, 0x0426, 0x0427,
    0x0428, 0x0429, 0x042A, 0x042B, 0x042C, 0x042D, 0x042E, 0x042F, 0x0430, 0x0431, 0x0432, 0x0433,
    0x0434, 0x0435, 0x0436, 0x0437, 0x0438, 0x0439, 0x043A, 0x043B, 0x043C, 0x043D, 0x043E, 0x043F,
    0x0440, 0x0441, 0x0442, 0x0443, 0x0444, 0x0445, 0x0446, 0x0447, 0x0448, 0x0449, 0x044A, 0x044B,
    0x044C, 0x044D, 0x044E, 0x044F, 0x2116, 0x0451, 0x0452, 0x0453, 0x0454, 0x0455, 0x0456, 0x0457,
    0x0458, 0x0459, 0x045A, 0x045B, 0x045C, 0x00A7, 0x045E, 0x045F,
];

const ISO_8859_15: [u16; 128] = [
    0x0080, 0x0081, 0x0082, 0x0083, 0x0084, 0x0085, 0x0086, 0x0087, 0x0088, 0x0089, 0x008A, 0x008B,
    0x008C, 0x008D, 0x008E, 0x008F, 0x0090, 0x0091, 0x0092, 0x0093, 0x0094, 0x0095, 0x0096, 0x0097,
    0x0098, 0x0099, 0x009A, 0x009B, 0x009C, 0x009D, 0x009E, 0x009F, 0x00A0, 0x00A1, 0x00A2, 0x00A3,
    0x20AC, 0x00A5, 0x0160, 0x00A7, 0x0161, 0x00A9, 0x00AA, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x00AF,
    0x00B0, 0x00B1, 0x00B2, 0x00B3, 0x017D, 0x00B5, 0x00B6, 0x00B7, 0x017E, 0x00B9, 0x00BA, 0x00BB,
    0x0152, 0x0153, 0x0178, 0x00BF, 0x00C0, 0x00C1, 0x00C2, 0x00C3, 0x00C4, 0x00C5, 0x00C6, 0x00C7,
    0x00C8, 0x00C9, 0x00CA, 0x00CB, 0x00CC, 0x00CD, 0x00CE, 0x00CF, 0x00D0, 0x00D1, 0x00D2, 0x00D3,
    0x00D4, 0x00D5, 0x00D6, 0x00D7, 0x00D8, 0x00D9, 0x00DA, 0x00DB, 0x00DC, 0x00DD, 0x00DE, 0x00DF,
    0x00E0, 0x00E1, 0x00E2, 0x00E3, 0x00E4, 0x00E5, 0x00E6, 0x00E7, 0x00E8, 0x00E9, 0x00EA, 0x00EB,
    0x00EC, 0x00ED, 0x00EE, 0x00EF, 0x00F0, 0x00F1, 0x00F2, 0x00F3, 0x00F4, 0x00F5, 0x00F6, 0x00F7,
    0x00F8, 0x00F9, 0x00FA, 0x00FB, 0x00FC, 0x00FD, 0x00FE, 0x00FF,
];

const IBM866: [u16; 128] = [
    0x0410, 0x0411, 0x0412, 0x0413, 0x0414, 0x0415, 0x0416, 0x0417, 0x0418, 0x0419, 0x041A, 0x041B,
    0x041C, 0x041D, 0x041E, 0x041F, 0x0420, 0x0421, 0x0422, 0x0423, 0x0424, 0x0425, 0x0426, 0x0427,
    0x0428, 0x0429, 0x042A, 0x042B, 0x042C, 0x042D, 0x042E, 0x042F, 0x0430, 0x0431, 0x0432, 0x0433,
    0x0434, 0x0435, 0x0436, 0x0437, 0x0438, 0x0439, 0x043A, 0x043B, 0x043C, 0x043D, 0x043E, 0x043F,
    0x2591, 0x2592, 0x2593, 0x2502, 0x2524, 0x2561, 0x2562, 0x2556, 0x2555, 0x2563, 0x2551, 0x2557,
    0x255D, 0x255C, 0x255B, 0x2510, 0x2514, 0x2534, 0x252C, 0x251C, 0x2500, 0x253C, 0x255E, 0x255F,
    0x255A, 0x2554, 0x2569, 0x2566, 0x2560, 0x2550, 0x256C, 0x2567, 0x2568, 0x2564, 0x2565, 0x2559,
    0x2558, 0x2552, 0x2553, 0x256B, 0x256A, 0x2518, 0x250C, 0x2588, 0x2584, 0x258C, 0x2590, 0x2580,
    0x0440, 0x0441, 0x0442, 0x0443, 0x0444, 0x0445, 0x0446, 0x0447, 0x0448, 0x0449, 0x044A, 0x044B,
    0x044C, 0x044D, 0x044E, 0x044F, 0x0401, 0x0451, 0x0404, 0x0454, 0x0407, 0x0457, 0x040E, 0x045E,
    0x00B0, 0x2219, 0x00B7, 0x221A, 0x2116, 0x00A4, 0x25A0, 0x00A0,
];

/// Every converter here, in a fixed order (a checkpoint keeps a file's as
/// its place in this list).
const CONVERTERS: &[Cnv] = &[
    Cnv::Utf8,
    Cnv::Sbcs(&ISO_8859_1),
    Cnv::Sbcs(&US_ASCII),
    Cnv::Sbcs(&WINDOWS_1252),
    Cnv::Sbcs(&WINDOWS_1251),
    Cnv::Sbcs(&WINDOWS_1250),
    Cnv::Sbcs(&KOI8_R),
    Cnv::Sbcs(&ISO_8859_2),
    Cnv::Sbcs(&ISO_8859_5),
    Cnv::Sbcs(&ISO_8859_15),
    Cnv::Sbcs(&IBM866),
    Cnv::Mbcs(&icu_mbcs::GBK),
    Cnv::Mbcs(&icu_mbcs::GB18030),
    Cnv::Mbcs(&icu_mbcs::EUC_KR),
    Cnv::Mbcs(&icu_mbcs::BIG5),
    Cnv::Mbcs(&icu_mbcs::SHIFT_JIS),
    Cnv::Mbcs(&icu_mbcs::EUC_JP),
    Cnv::Mbcs(&icu_mbcs::WINDOWS_949),
    Cnv::Mbcs(&icu_mbcs::CP949),
    Cnv::Iso2022(&icu_iso2022::ISO_2022_JP),
    Cnv::Iso2022(&icu_iso2022::ISO_2022_JP_1),
    Cnv::Iso2022(&icu_iso2022::ISO_2022_JP_2),
    Cnv::Iso2022(&icu_iso2022::ISO_2022_JP_3),
    Cnv::Iso2022(&icu_iso2022::ISO_2022_JP_4),
    Cnv::Iso2022(&icu_iso2022::ISO_2022_KR),
    Cnv::Iso2022(&icu_iso2022::ISO_2022_CN),
    Cnv::Iso2022(&icu_iso2022::ISO_2022_CN_1),
    Cnv::Iso2022(&icu_iso2022::ISO_2022_CN_2),
];

impl Cnv {
    /// Its place in [`CONVERTERS`].
    pub fn id(self) -> i32 {
        CONVERTERS
            .iter()
            .position(|&c| c == self)
            .map_or(-1, |k| k as i32)
    }

    /// The converter at place `id` of [`CONVERTERS`].
    pub fn from_id(id: i32) -> Option<Cnv> {
        usize::try_from(id)
            .ok()
            .and_then(|k| CONVERTERS.get(k).copied())
    }
}

/// The aliases, as [`strip`] leaves them, and their converters.
const ALIASES: &[(&str, Cnv)] = &[
    ("646", Cnv::Sbcs(&US_ASCII)),
    ("819", Cnv::Sbcs(&ISO_8859_1)),
    ("866", Cnv::Sbcs(&IBM866)),
    ("88591", Cnv::Sbcs(&ISO_8859_1)),
    ("885915", Cnv::Sbcs(&ISO_8859_15)),
    ("88592", Cnv::Sbcs(&ISO_8859_2)),
    ("88595", Cnv::Sbcs(&ISO_8859_5)),
    ("912", Cnv::Sbcs(&ISO_8859_2)),
    ("915", Cnv::Sbcs(&ISO_8859_5)),
    ("923", Cnv::Sbcs(&ISO_8859_15)),
    ("ansi1251", Cnv::Sbcs(&WINDOWS_1251)),
    ("ansix341968", Cnv::Sbcs(&US_ASCII)),
    ("ansix341986", Cnv::Sbcs(&US_ASCII)),
    ("ascii", Cnv::Sbcs(&US_ASCII)),
    ("ascii7", Cnv::Sbcs(&US_ASCII)),
    ("cp1208", Cnv::Utf8),
    ("cp1250", Cnv::Sbcs(&WINDOWS_1250)),
    ("cp1251", Cnv::Sbcs(&WINDOWS_1251)),
    ("cp1252", Cnv::Sbcs(&WINDOWS_1252)),
    ("cp367", Cnv::Sbcs(&US_ASCII)),
    ("cp819", Cnv::Sbcs(&ISO_8859_1)),
    ("cp866", Cnv::Sbcs(&IBM866)),
    ("cp878", Cnv::Sbcs(&KOI8_R)),
    ("cp912", Cnv::Sbcs(&ISO_8859_2)),
    ("cp915", Cnv::Sbcs(&ISO_8859_5)),
    ("cp923", Cnv::Sbcs(&ISO_8859_15)),
    ("csascii", Cnv::Sbcs(&US_ASCII)),
    ("csibm866", Cnv::Sbcs(&IBM866)),
    ("csisolatin0", Cnv::Sbcs(&ISO_8859_15)),
    ("csisolatin1", Cnv::Sbcs(&ISO_8859_1)),
    ("csisolatin2", Cnv::Sbcs(&ISO_8859_2)),
    ("csisolatin9", Cnv::Sbcs(&ISO_8859_15)),
    ("csisolatincyrillic", Cnv::Sbcs(&ISO_8859_5)),
    ("cskoi8r", Cnv::Sbcs(&KOI8_R)),
    ("cyrillic", Cnv::Sbcs(&ISO_8859_5)),
    ("ibm1208", Cnv::Utf8),
    ("ibm1209", Cnv::Utf8),
    ("ibm13496", Cnv::Utf8),
    ("ibm13497", Cnv::Utf8),
    ("ibm17592", Cnv::Utf8),
    ("ibm17593", Cnv::Utf8),
    ("ibm367", Cnv::Sbcs(&US_ASCII)),
    ("ibm5304", Cnv::Utf8),
    ("ibm5305", Cnv::Utf8),
    ("ibm5346", Cnv::Sbcs(&WINDOWS_1250)),
    ("ibm5346p1001998", Cnv::Sbcs(&WINDOWS_1250)),
    ("ibm5347", Cnv::Sbcs(&WINDOWS_1251)),
    ("ibm5347p1001998", Cnv::Sbcs(&WINDOWS_1251)),
    ("ibm5348", Cnv::Sbcs(&WINDOWS_1252)),
    ("ibm5348p1001997", Cnv::Sbcs(&WINDOWS_1252)),
    ("ibm819", Cnv::Sbcs(&ISO_8859_1)),
    ("ibm866", Cnv::Sbcs(&IBM866)),
    ("ibm866p1001995", Cnv::Sbcs(&IBM866)),
    ("ibm878", Cnv::Sbcs(&KOI8_R)),
    ("ibm878p1001996", Cnv::Sbcs(&KOI8_R)),
    ("ibm912", Cnv::Sbcs(&ISO_8859_2)),
    ("ibm912p1001995", Cnv::Sbcs(&ISO_8859_2)),
    ("ibm915", Cnv::Sbcs(&ISO_8859_5)),
    ("ibm915p1001995", Cnv::Sbcs(&ISO_8859_5)),
    ("ibm923", Cnv::Sbcs(&ISO_8859_15)),
    ("ibm923p1001998", Cnv::Sbcs(&ISO_8859_15)),
    ("iso646irv1983", Cnv::Sbcs(&US_ASCII)),
    ("iso646irv1991", Cnv::Sbcs(&US_ASCII)),
    ("iso646us", Cnv::Sbcs(&US_ASCII)),
    ("iso88591", Cnv::Sbcs(&ISO_8859_1)),
    ("iso885911987", Cnv::Sbcs(&ISO_8859_1)),
    ("iso885915", Cnv::Sbcs(&ISO_8859_15)),
    ("iso885915fdis", Cnv::Sbcs(&ISO_8859_15)),
    ("iso88592", Cnv::Sbcs(&ISO_8859_2)),
    ("iso885921987", Cnv::Sbcs(&ISO_8859_2)),
    ("iso88595", Cnv::Sbcs(&ISO_8859_5)),
    ("iso885951988", Cnv::Sbcs(&ISO_8859_5)),
    ("isoir100", Cnv::Sbcs(&ISO_8859_1)),
    ("isoir101", Cnv::Sbcs(&ISO_8859_2)),
    ("isoir144", Cnv::Sbcs(&ISO_8859_5)),
    ("isoir6", Cnv::Sbcs(&US_ASCII)),
    ("koi8", Cnv::Sbcs(&KOI8_R)),
    ("koi8r", Cnv::Sbcs(&KOI8_R)),
    ("l1", Cnv::Sbcs(&ISO_8859_1)),
    ("l2", Cnv::Sbcs(&ISO_8859_2)),
    ("l9", Cnv::Sbcs(&ISO_8859_15)),
    ("latin0", Cnv::Sbcs(&ISO_8859_15)),
    ("latin1", Cnv::Sbcs(&ISO_8859_1)),
    ("latin2", Cnv::Sbcs(&ISO_8859_2)),
    ("latin9", Cnv::Sbcs(&ISO_8859_15)),
    ("unicode11utf8", Cnv::Utf8),
    ("unicode20utf8", Cnv::Utf8),
    ("us", Cnv::Sbcs(&US_ASCII)),
    ("usascii", Cnv::Sbcs(&US_ASCII)),
    ("utf8", Cnv::Utf8),
    ("windows1250", Cnv::Sbcs(&WINDOWS_1250)),
    ("windows1251", Cnv::Sbcs(&WINDOWS_1251)),
    ("windows1252", Cnv::Sbcs(&WINDOWS_1252)),
    ("windows20127", Cnv::Sbcs(&US_ASCII)),
    ("windows20866", Cnv::Sbcs(&KOI8_R)),
    ("windows28592", Cnv::Sbcs(&ISO_8859_2)),
    ("windows28595", Cnv::Sbcs(&ISO_8859_5)),
    ("windows28605", Cnv::Sbcs(&ISO_8859_15)),
    ("windows65001", Cnv::Utf8),
    ("xutf8j", Cnv::Utf8),
    ("5601", Cnv::Mbcs(&icu_mbcs::EUC_KR)),
    ("970", Cnv::Mbcs(&icu_mbcs::EUC_KR)),
    ("big5", Cnv::Mbcs(&icu_mbcs::BIG5)),
    ("cp932", Cnv::Mbcs(&icu_mbcs::SHIFT_JIS)),
    ("cp936", Cnv::Mbcs(&icu_mbcs::GBK)),
    ("cp943c", Cnv::Mbcs(&icu_mbcs::SHIFT_JIS)),
    ("cp970", Cnv::Mbcs(&icu_mbcs::EUC_KR)),
    ("csbig5", Cnv::Mbcs(&icu_mbcs::BIG5)),
    ("cseuckr", Cnv::Mbcs(&icu_mbcs::EUC_KR)),
    ("cseucpkdfmtjapanese", Cnv::Mbcs(&icu_mbcs::EUC_JP)),
    ("csshiftjis", Cnv::Mbcs(&icu_mbcs::SHIFT_JIS)),
    ("cswindows31j", Cnv::Mbcs(&icu_mbcs::SHIFT_JIS)),
    ("eucjis", Cnv::Mbcs(&icu_mbcs::EUC_JP)),
    ("eucjp", Cnv::Mbcs(&icu_mbcs::EUC_JP)),
    ("eucjp2007", Cnv::Mbcs(&icu_mbcs::EUC_JP)),
    ("euckr", Cnv::Mbcs(&icu_mbcs::EUC_KR)),
    (
        "extendedunixcodepackedformatforjapanese",
        Cnv::Mbcs(&icu_mbcs::EUC_JP),
    ),
    ("gb18030", Cnv::Mbcs(&icu_mbcs::GB18030)),
    ("gb180302022", Cnv::Mbcs(&icu_mbcs::GB18030)),
    ("gbk", Cnv::Mbcs(&icu_mbcs::GBK)),
    ("ibm1392", Cnv::Mbcs(&icu_mbcs::GB18030)),
    ("ibm943c", Cnv::Mbcs(&icu_mbcs::SHIFT_JIS)),
    ("ibm943p15a2003", Cnv::Mbcs(&icu_mbcs::SHIFT_JIS)),
    ("ibm943vsubvpua", Cnv::Mbcs(&icu_mbcs::SHIFT_JIS)),
    ("ibm970", Cnv::Mbcs(&icu_mbcs::EUC_KR)),
    ("ibm970p110p1102006u2", Cnv::Mbcs(&icu_mbcs::EUC_KR)),
    ("ibm970vpua", Cnv::Mbcs(&icu_mbcs::EUC_KR)),
    ("ibmeuckr", Cnv::Mbcs(&icu_mbcs::EUC_KR)),
    ("ms932", Cnv::Mbcs(&icu_mbcs::SHIFT_JIS)),
    ("ms936", Cnv::Mbcs(&icu_mbcs::GBK)),
    ("ms950", Cnv::Mbcs(&icu_mbcs::BIG5)),
    ("mskanji", Cnv::Mbcs(&icu_mbcs::SHIFT_JIS)),
    ("pck", Cnv::Mbcs(&icu_mbcs::SHIFT_JIS)),
    ("shiftjis", Cnv::Mbcs(&icu_mbcs::SHIFT_JIS)),
    ("sjis", Cnv::Mbcs(&icu_mbcs::SHIFT_JIS)),
    ("ujis", Cnv::Mbcs(&icu_mbcs::EUC_JP)),
    ("windows31j", Cnv::Mbcs(&icu_mbcs::SHIFT_JIS)),
    ("windows51949", Cnv::Mbcs(&icu_mbcs::EUC_KR)),
    ("windows54936", Cnv::Mbcs(&icu_mbcs::GB18030)),
    ("windows932", Cnv::Mbcs(&icu_mbcs::SHIFT_JIS)),
    ("windows936", Cnv::Mbcs(&icu_mbcs::GBK)),
    ("windows9362000", Cnv::Mbcs(&icu_mbcs::GBK)),
    ("windows950", Cnv::Mbcs(&icu_mbcs::BIG5)),
    ("windows9502000", Cnv::Mbcs(&icu_mbcs::BIG5)),
    ("xbig5", Cnv::Mbcs(&icu_mbcs::BIG5)),
    ("xeucjp", Cnv::Mbcs(&icu_mbcs::EUC_JP)),
    ("xibm970", Cnv::Mbcs(&icu_mbcs::EUC_KR)),
    ("xjisautodetect", Cnv::Mbcs(&icu_mbcs::SHIFT_JIS)),
    ("xms932213", Cnv::Mbcs(&icu_mbcs::SHIFT_JIS)),
    ("xmscp932", Cnv::Mbcs(&icu_mbcs::SHIFT_JIS)),
    ("xsjis", Cnv::Mbcs(&icu_mbcs::SHIFT_JIS)),
    ("xwindows950", Cnv::Mbcs(&icu_mbcs::BIG5)),
    ("windows9492000", Cnv::Mbcs(&icu_mbcs::WINDOWS_949)),
    ("windows949", Cnv::Mbcs(&icu_mbcs::WINDOWS_949)),
    ("ksc56011987", Cnv::Mbcs(&icu_mbcs::WINDOWS_949)),
    ("ksc56011989", Cnv::Mbcs(&icu_mbcs::WINDOWS_949)),
    ("ksc5601", Cnv::Mbcs(&icu_mbcs::WINDOWS_949)),
    ("csksc56011987", Cnv::Mbcs(&icu_mbcs::WINDOWS_949)),
    ("korean", Cnv::Mbcs(&icu_mbcs::WINDOWS_949)),
    ("isoir149", Cnv::Mbcs(&icu_mbcs::WINDOWS_949)),
    ("ms949", Cnv::Mbcs(&icu_mbcs::WINDOWS_949)),
    ("xksc5601", Cnv::Mbcs(&icu_mbcs::WINDOWS_949)),
    ("ibm949p1101999", Cnv::Mbcs(&icu_mbcs::CP949)),
    ("ibm949", Cnv::Mbcs(&icu_mbcs::CP949)),
    ("cp949", Cnv::Mbcs(&icu_mbcs::CP949)),
    ("949", Cnv::Mbcs(&icu_mbcs::CP949)),
    ("ibm949vasciivsubvpua", Cnv::Mbcs(&icu_mbcs::CP949)),
    ("xibm949", Cnv::Mbcs(&icu_mbcs::CP949)),
    ("iso2022jp", Cnv::Iso2022(&icu_iso2022::ISO_2022_JP)),
    ("csiso2022jp", Cnv::Iso2022(&icu_iso2022::ISO_2022_JP)),
    ("xwindowsiso2022jp", Cnv::Iso2022(&icu_iso2022::ISO_2022_JP)),
    ("xwindows50220", Cnv::Iso2022(&icu_iso2022::ISO_2022_JP)),
    ("iso2022jp1", Cnv::Iso2022(&icu_iso2022::ISO_2022_JP_1)),
    ("jisencoding", Cnv::Iso2022(&icu_iso2022::ISO_2022_JP_1)),
    ("csjisencoding", Cnv::Iso2022(&icu_iso2022::ISO_2022_JP_1)),
    ("ibm5054", Cnv::Iso2022(&icu_iso2022::ISO_2022_JP_1)),
    ("jis", Cnv::Iso2022(&icu_iso2022::ISO_2022_JP_1)),
    ("xwindows50221", Cnv::Iso2022(&icu_iso2022::ISO_2022_JP_1)),
    ("iso2022jp2", Cnv::Iso2022(&icu_iso2022::ISO_2022_JP_2)),
    ("csiso2022jp2", Cnv::Iso2022(&icu_iso2022::ISO_2022_JP_2)),
    ("jis7", Cnv::Iso2022(&icu_iso2022::ISO_2022_JP_3)),
    ("jis8", Cnv::Iso2022(&icu_iso2022::ISO_2022_JP_4)),
    ("iso2022kr", Cnv::Iso2022(&icu_iso2022::ISO_2022_KR)),
    ("csiso2022kr", Cnv::Iso2022(&icu_iso2022::ISO_2022_KR)),
    ("iso2022cn", Cnv::Iso2022(&icu_iso2022::ISO_2022_CN)),
    ("csiso2022cn", Cnv::Iso2022(&icu_iso2022::ISO_2022_CN)),
    ("xiso2022cngb", Cnv::Iso2022(&icu_iso2022::ISO_2022_CN)),
    ("iso2022cnext", Cnv::Iso2022(&icu_iso2022::ISO_2022_CN_1)),
    ("iso2022cncns", Cnv::Iso2022(&icu_iso2022::ISO_2022_CN_2)),
    ("xiso2022cncns", Cnv::Iso2022(&icu_iso2022::ISO_2022_CN_2)),
];

/// ICU's `ucnv_io_stripASCIIForCompare`: a name with its letters in lower
/// case and only its letters and digits kept, less a `0` that starts a
/// run of digits before another digit.
pub fn strip(name: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut after_digit = false;
    for (i, &c) in name.iter().enumerate() {
        match c {
            b'0' => {
                let next = name.get(i + 1).copied().unwrap_or(0);
                if !after_digit && next.is_ascii_digit() {
                    continue;
                }
                out.push(c);
            }
            b'1'..=b'9' => {
                after_digit = true;
                out.push(c);
            }
            c if c.is_ascii_alphabetic() => {
                after_digit = false;
                out.push(c.to_ascii_lowercase());
            }
            _ => after_digit = false,
        }
    }
    out
}

/// `ucnv_open(name)`: the converter, if it is one of these. ICU looks the
/// name up to its first comma; the options after it choose the ISO-2022
/// converter of `ISO_2022,locale=ja,version=2`, and an alias of an ISO-2022
/// converter brings its own options, which win over the name's. Other
/// names with options (`name,swaplfnl`) are not found here.
pub fn open(name: &[u8]) -> Option<Cnv> {
    let (base, opts) = match name.iter().position(|&c| c == b',') {
        Some(k) => (&name[..k], Some(&name[k..])),
        None => (name, None),
    };
    let key = strip(base);
    if key == b"iso2022" {
        let (locale, version) = options(opts.unwrap_or(b""))?;
        return icu_iso2022::open(&locale, version).map(Cnv::Iso2022);
    }
    let c = ALIASES
        .iter()
        .find(|(k, _)| k.as_bytes() == key.as_slice())
        .map(|&(_, c)| c)?;
    match (c, opts) {
        (Cnv::Iso2022(_), _) | (_, None) => Some(c),
        // ICU's MBCS converters ignore `version=` and `swaplfnl` (an
        // EBCDIC table's option): TL2026 xetex reads `GBK,version=1` and
        // `Shift_JIS,swaplfnl` as GBK and Shift_JIS
        (Cnv::Mbcs(_), Some(o)) => options(o).map(|_| c),
        _ => None,
    }
}

/// ucnv_bld.cpp's `parseConverterOptions` on what follows a name: the last
/// `locale=` value and `version=` digit (`version=` with nothing after it
/// is 0 and ends the options); None for a locale ICU finds too long.
fn options(mut s: &[u8]) -> Option<(Vec<u8>, u32)> {
    let (mut locale, mut version) = (Vec::new(), 0);
    while let Some(&c) = s.first() {
        if c == b',' {
            s = &s[1..];
        }
        if let Some(r) = s.strip_prefix(b"locale=") {
            let end = r.iter().position(|&c| c == b',').unwrap_or(r.len());
            if end >= 157 {
                return None; // ULOC_FULLNAME_CAPACITY
            }
            locale = r[..end].to_vec();
            s = &r[end..];
        } else if let Some(r) = s.strip_prefix(b"version=") {
            match r.first() {
                None => return Some((locale, 0)),
                Some(d) if d.is_ascii_digit() => {
                    version = (d - b'0') as u32;
                    s = &r[1..];
                }
                Some(_) => s = r,
            }
        } else if let Some(r) = s.strip_prefix(b"swaplfnl") {
            s = r;
        } else {
            match s.iter().position(|&c| c == b',') {
                Some(k) => s = &s[k + 1..],
                None => break,
            }
        }
    }
    Some((locale, version))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `system::InputCnv::open` resolves names with `crate::ucnv` (ICU's
    /// alias table) and comes here only for a converter that `ucnv` does
    /// not port: every alias of an ISO-2022 converter must get here and
    /// open the same converter, and every other alias must be one `ucnv`
    /// opens itself. `ucnv` has every table of ICU's data, the multi-byte
    /// ones included (`crate::ucnv_mbcs`), so the multi-byte converters
    /// here are no longer reached; each of their aliases must read lines
    /// as `ucnv` reads them.
    #[test]
    fn ucnv_leaves_exactly_these_converters_here() {
        use crate::system::InputCnv;
        // a fixed pseudo-random sequence (xorshift)
        let mut seed = 0x2490_2382_u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for &(name, c) in ALIASES {
            let got = InputCnv::open(name.as_bytes());
            match c {
                Cnv::Iso2022(_) => assert_eq!(got, Ok(InputCnv::Cnv(c)), "{name}"),
                Cnv::Mbcs(m) => {
                    let Ok(InputCnv::Ucnv(u)) = got else {
                        panic!("{name}: {got:?}")
                    };
                    for k in 0..400 {
                        let len = (next() % 24) as usize;
                        let line: Vec<u8> = (0..len)
                            .map(|_| {
                                let r = next();
                                // high bytes mostly, as multi-byte text is
                                let b = if k % 2 == 0 { r as u8 | 0x80 } else { r as u8 };
                                if b == b'\n' || b == b'\r' {
                                    b'a'
                                } else {
                                    b
                                }
                            })
                            .collect();
                        let mut want = Vec::new();
                        crate::ucnv::to_unicode(u, &line, &mut want);
                        assert_eq!(icu_mbcs::decode(m, &line), want, "{name}: {line:02x?}");
                    }
                }
                _ => assert!(matches!(got, Ok(InputCnv::Ucnv(_))), "{name}: {got:?}"),
            }
        }
        for name in [&b"ISO_2022,locale=ja,version=2"[..], b"ISO-2022-KR", b"JIS"] {
            assert_eq!(
                InputCnv::open(name).map_err(|_| ()),
                open(name).map(InputCnv::Cnv).ok_or(())
            );
        }
    }

    #[test]
    fn names_match_as_icu_matches_them() {
        assert_eq!(strip(b"ISO_8859-01"), b"iso88591");
        assert_eq!(strip(b"=cp1252"), b"cp1252");
        assert_eq!(strip(b"ibm-0819"), b"ibm819");
        assert_eq!(open(b"UTF-8"), Some(Cnv::Utf8));
        assert_eq!(open(b"utf-8"), Some(Cnv::Utf8));
        assert!(matches!(open(b"=cp1252"), Some(Cnv::Sbcs(t)) if t[0] == 0x20AC && t[1] == 0x81));
        assert!(matches!(open(b"Latin-1"), Some(Cnv::Sbcs(t)) if t[0] == 0x80));
        assert!(matches!(open(b"US-ASCII"), Some(Cnv::Sbcs(t)) if t[0] == 0xFFFD));
        assert_eq!(open(b"no-such-encoding"), None);
        assert_eq!(open(b"GBK,version=1"), open(b"GBK"));
        assert_eq!(open(b"Shift_JIS,swaplfnl"), open(b"Shift_JIS"));
        assert!(open(b"GBK").is_some());
        use crate::system::InputCnv;
        // `crate::ucnv` opens these (keeping `version`, which ICU's
        // multi-byte converters ignore): they read as the names alone
        for (with, without) in [
            (&b"GBK,version=1"[..], &b"GBK"[..]),
            (b"Shift_JIS,swaplfnl", b"Shift_JIS"),
        ] {
            let line = b"a\x81\x40\x82\xa0\xb0\xa1\xff\x83";
            let read = |n: &[u8]| match InputCnv::open(n) {
                Ok(InputCnv::Ucnv(u)) => {
                    let mut out = Vec::new();
                    crate::ucnv::to_unicode(u, line, &mut out);
                    out
                }
                got => panic!("{got:?}"),
            };
            assert_eq!(read(with), read(without));
        }
        // as ICU 78 opens them (uconv, ucnv_getName)
        let iso = |n: &[u8]| match open(n) {
            Some(Cnv::Iso2022(c)) => Some(c),
            _ => None,
        };
        use icu_iso2022::{
            ISO_2022_CN, ISO_2022_CN_1, ISO_2022_JP, ISO_2022_JP_1, ISO_2022_JP_2, ISO_2022_KR,
        };
        for (name, want) in [
            (&b"ISO-2022-JP"[..], Some(&ISO_2022_JP)),
            (b"ISO_2022,locale=ja,version=2", Some(&ISO_2022_JP_2)),
            (b"ISO-2022,locale=ko", Some(&ISO_2022_KR)),
            (b"iso2022,locale=zh,version=1", Some(&ISO_2022_CN_1)),
            (b"ISO_2022,locale=ja_JP", Some(&ISO_2022_JP)),
            (b"ISO_2022,locale=jp", Some(&ISO_2022_JP)),
            (b"ISO_2022,locale=JA", None),
            (b"ISO_2022", None),
            (b"ISO-2022-JP,version=2", Some(&ISO_2022_JP)),
            (b"ISO_2022,version=2,locale=ja", Some(&ISO_2022_JP_2)),
            (b"ISO_2022,locale=ja,version=5", None),
            (b"ISO_2022,locale=zh,version=3", None),
            (b"ISO_2022,locale=ja,version=x", Some(&ISO_2022_JP)),
            (b"ISO_2022,locale=ja,version=29", Some(&ISO_2022_JP_2)),
            (b"ISO_2022,locale=cn", Some(&ISO_2022_CN)),
            (b"ISO_2022,locale=kr_x", Some(&ISO_2022_KR)),
            (b"ISO_2022,locale=japan", None),
            (b"ISO-2022-JP-2,locale=ko", Some(&ISO_2022_JP_2)),
            (b"JIS", Some(&ISO_2022_JP_1)),
        ] {
            assert_eq!(iso(name), want, "{}", String::from_utf8_lossy(name));
        }
        assert_eq!(open(b"korean"), Some(Cnv::Mbcs(&icu_mbcs::WINDOWS_949)));
        assert_eq!(
            open(b"KS_C_5601-1987"),
            Some(Cnv::Mbcs(&icu_mbcs::WINDOWS_949))
        );
        assert_eq!(open(b"cp949"), Some(Cnv::Mbcs(&icu_mbcs::CP949)));
        for (k, &c) in CONVERTERS.iter().enumerate() {
            assert_eq!(c.id(), k as i32);
            assert_eq!(Cnv::from_id(k as i32), Some(c));
        }
    }
}
