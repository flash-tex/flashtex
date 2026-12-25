//! The archive `flashtex pack` writes: a `.zip`, or a `.tar.gz`. Both are
//! made in memory from (name, bytes) and hold plain files only; the
//! compressor is crates/pdf's.

use flashtex_pdf::deflate::zlib_compress;

/// A file of the archive: its name (`/`-separated, relative) and bytes.
pub struct Entry {
    pub name: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Zip,
    TarGz,
}

impl Format {
    /// By the file's name.
    pub fn of(name: &str) -> Result<Format, String> {
        let n = name.to_ascii_lowercase();
        if n.ends_with(".zip") {
            Ok(Format::Zip)
        } else if n.ends_with(".tar.gz") || n.ends_with(".tgz") {
            Ok(Format::TarGz)
        } else {
            Err(format!("{name}: the archive is a .zip, .tar.gz or .tgz"))
        }
    }
}

/// `unix`: every file's modification time, in seconds since 1970 (UTC).
pub fn write(format: Format, files: &[Entry], unix: u64) -> Result<Vec<u8>, String> {
    match format {
        Format::Zip => zip(files, unix),
        Format::TarGz => tar(files, unix).map(|t| gzip(&t)),
    }
}

fn crc32(b: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, t) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 == 1 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        *t = c;
    }
    !b.iter().fold(!0u32, |c, &x| {
        table[((c ^ u32::from(x)) & 0xff) as usize] ^ (c >> 8)
    })
}

/// Raw DEFLATE: zlib's stream without its header and checksum.
fn deflate(b: &[u8]) -> Vec<u8> {
    let z = zlib_compress(b);
    z[2..z.len() - 4].to_vec()
}

/// MS-DOS date and time (UTC), as a zip keeps them: from 1980 on, two
/// seconds apart.
fn dos_time(unix: u64) -> (u16, u16) {
    let ((y, m, d), secs) = (civil(unix), unix % 86400);
    if y < 1980 {
        return (0x21, 0);
    }
    let y = (y - 1980).min(127);
    let date = (y << 9 | m << 5 | d) as u16;
    let time = (secs / 3600) << 11 | (secs / 60 % 60) << 5 | ((secs % 60) / 2);
    (date, time as u16)
}

/// The year, month and day (UTC).
pub fn civil(unix: u64) -> (i64, i64, i64) {
    let days = (unix / 86400) as i64;
    // days since 1970 to a civil date (H. Hinnant's algorithm)
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn zip(files: &[Entry], unix: u64) -> Result<Vec<u8>, String> {
    let too_big = || "the files are too big for a .zip; write a .tar.gz".to_string();
    let count = u16::try_from(files.len()).map_err(|_| too_big())?;
    let (date, time) = dos_time(unix);
    let (mut out, mut dir) = (Vec::new(), Vec::new());
    for f in files {
        let at = u32::try_from(out.len()).map_err(|_| too_big())?;
        let size = u32::try_from(f.bytes.len()).map_err(|_| too_big())?;
        let small = deflate(&f.bytes);
        let (method, data) = if small.len() < f.bytes.len() {
            (8u16, &small)
        } else {
            (0u16, &f.bytes)
        };
        let len = u16::try_from(f.name.len()).map_err(|_| too_big())?;
        // what the two headers of a file share
        let mut common = Vec::new();
        common.extend(20u16.to_le_bytes()); // version needed: 2.0
        common.extend(0x0800u16.to_le_bytes()); // names in UTF-8
        common.extend(method.to_le_bytes());
        common.extend(time.to_le_bytes());
        common.extend(date.to_le_bytes());
        common.extend(crc32(&f.bytes).to_le_bytes());
        common.extend((data.len() as u32).to_le_bytes());
        common.extend(size.to_le_bytes());
        common.extend(len.to_le_bytes());
        common.extend(0u16.to_le_bytes()); // no extra field
        out.extend(b"PK\x03\x04");
        out.extend(&common);
        out.extend(f.name.as_bytes());
        out.extend(data);
        dir.extend(b"PK\x01\x02");
        dir.extend((3u16 << 8 | 20).to_le_bytes()); // made on Unix
        dir.extend(&common);
        dir.extend([0; 6]); // no comment, disk 0, no internal attributes
        dir.extend((0o100_644u32 << 16).to_le_bytes());
        dir.extend(at.to_le_bytes());
        dir.extend(f.name.as_bytes());
    }
    let at = u32::try_from(out.len()).map_err(|_| too_big())?;
    let len = u32::try_from(dir.len()).map_err(|_| too_big())?;
    out.extend(dir);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(count.to_le_bytes());
    out.extend(count.to_le_bytes());
    out.extend(len.to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    Ok(out)
}

fn tar(files: &[Entry], unix: u64) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    for f in files {
        // a name past 100 bytes is split at a `/`: ustar's prefix
        let (prefix, name) = if f.name.len() <= 100 {
            ("", f.name.as_str())
        } else {
            f.name
                .match_indices('/')
                .map(|(i, _)| (&f.name[..i], &f.name[i + 1..]))
                .find(|(p, n)| p.len() <= 155 && !n.is_empty() && n.len() <= 100)
                .ok_or_else(|| format!("{}: too long a name for a .tar; write a .zip", f.name))?
        };
        let mut h = [0u8; 512];
        let mut put = |at: usize, s: &[u8]| h[at..at + s.len()].copy_from_slice(s);
        put(0, name.as_bytes());
        put(100, b"0000644\0");
        put(108, b"0000000\0");
        put(116, b"0000000\0");
        put(124, format!("{:011o}\0", f.bytes.len()).as_bytes());
        put(136, format!("{unix:011o}\0").as_bytes());
        put(148, b"        ");
        put(156, b"0");
        put(257, b"ustar\x0000");
        put(345, prefix.as_bytes());
        let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
        h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        out.extend(h);
        out.extend(&f.bytes);
        out.resize(out.len().next_multiple_of(512), 0);
    }
    out.resize(out.len() + 1024, 0);
    Ok(out)
}

fn gzip(b: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255];
    out.extend(deflate(b));
    out.extend(crc32(b).to_le_bytes());
    out.extend((b.len() as u32).to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use flashtex_pdf::inflate::inflate_raw;

    fn files() -> Vec<Entry> {
        let long = format!("{}/{}.tex", "d".repeat(90), "n".repeat(60));
        vec![
            Entry {
                name: "main.tex".into(),
                bytes: "\\input{é}\n".repeat(50).into_bytes(),
            },
            Entry {
                name: "figs/é.png".into(),
                bytes: vec![1, 2, 3],
            },
            Entry {
                name: long,
                bytes: vec![],
            },
        ]
    }

    #[test]
    fn a_zip_lists_its_files_and_their_bytes() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        // 2026-12-24 06:55:30 UTC
        assert_eq!(
            dos_time(1_798_095_330),
            (46 << 9 | 12 << 5 | 24, 6 << 11 | 55 << 5 | 15)
        );
        let fs = files();
        let z = write(Format::Zip, &fs, 1_798_095_330).unwrap();
        let u16_at = |i: usize| usize::from(u16::from_le_bytes([z[i], z[i + 1]]));
        let u32_at = |i: usize| u32::from_le_bytes([z[i], z[i + 1], z[i + 2], z[i + 3]]) as usize;
        let end = z.len() - 22;
        assert_eq!(&z[end..end + 4], b"PK\x05\x06");
        assert_eq!(u16_at(end + 10), 3);
        let mut d = u32_at(end + 16);
        for f in &fs {
            assert_eq!(&z[d..d + 4], b"PK\x01\x02");
            let (n, at) = (u16_at(d + 28), u32_at(d + 42));
            assert_eq!(&z[d + 46..d + 46 + n], f.name.as_bytes());
            assert_eq!(&z[at..at + 4], b"PK\x03\x04");
            let start = at + 30 + u16_at(at + 26);
            let data = &z[start..start + u32_at(at + 18)];
            let bytes = match u16_at(at + 8) {
                8 => inflate_raw(data, 1 << 20).unwrap(),
                _ => data.to_vec(),
            };
            assert_eq!(bytes, f.bytes);
            assert_eq!(u32_at(at + 14) as u32, crc32(&f.bytes));
            d += 46 + n;
        }
        assert_eq!(d, end);
    }

    #[test]
    fn a_tar_gz_holds_them_too_and_refuses_a_name_it_cannot() {
        let fs = files();
        let g = write(Format::TarGz, &fs, 1_798_095_330).unwrap();
        let t = inflate_raw(&g[10..g.len() - 8], 1 << 20).unwrap();
        assert_eq!(t.len() % 512, 0);
        assert_eq!(&t[..9], b"main.tex\0");
        assert_eq!(&t[257..265], b"ustar\x0000");
        assert_eq!(&t[512..512 + fs[0].bytes.len()], fs[0].bytes);
        let long = t.windows(90).position(|w| w == [b'd'; 90]).unwrap();
        assert_eq!(long % 512, 345, "a long name's folder is the prefix");
        let bad = [Entry {
            name: "x".repeat(101),
            bytes: vec![],
        }];
        assert!(write(Format::TarGz, &bad, 0).is_err());
        assert!(write(Format::Zip, &bad, 0).is_ok());
        assert!(Format::of("a.rar").is_err());
        assert_eq!(Format::of("A.TGZ"), Ok(Format::TarGz));
    }
}
