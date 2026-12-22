//! biber on macOS: run this machine's slice of TeX Live's universal biber.
//!
//! TeX Live's `bin/universal-darwin/biber` (and the pinned mirror of it,
//! `bundle::biber`) is a universal (fat) Mach-O whose loader, on every run,
//! asks `/usr/bin/lipo -extract_family <arch>` to copy its own slice for
//! this machine into a cache and then executes that copy. macOS 26's `lipo`
//! no longer has `-extract_family`, so there biber stops with "extracting
//! arm64 binary with lipo failed" and no `.bbl` is made (and without the
//! Command Line Tools there is no `/usr/bin/lipo` at all). Each slice is a
//! complete biber (the packed Perl archive is inside it), so the host does
//! what the loader meant to do: it copies the slice for this machine out of
//! the fat file once (the same bytes `lipo -thin <arch>` writes) and runs
//! that. A file that is not a fat Mach-O, or has no slice for this machine,
//! runs as it is.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const FAT_MAGIC: u32 = 0xcafe_babe;
const FAT_MAGIC_64: u32 = 0xcafe_babf;
pub const CPU_TYPE_X86_64: u32 = 0x0100_0007;
pub const CPU_TYPE_ARM64: u32 = 0x0100_000c;

/// This machine's Mach-O CPU type.
pub fn host_cpu_type() -> Option<u32> {
    if cfg!(target_arch = "aarch64") {
        Some(CPU_TYPE_ARM64)
    } else if cfg!(target_arch = "x86_64") {
        Some(CPU_TYPE_X86_64)
    } else {
        None
    }
}

/// Where the slice for `cpu` lies in a fat Mach-O whose first bytes are
/// `head`: (offset, size). `None` when `head` is not a fat header or names
/// no such slice.
pub fn fat_slice(head: &[u8], cpu: u32) -> Option<(u64, u64)> {
    let be32 = |at: usize| -> Option<u32> {
        Some(u32::from_be_bytes(head.get(at..at + 4)?.try_into().ok()?))
    };
    let be64 = |at: usize| -> Option<u64> {
        Some(u64::from_be_bytes(head.get(at..at + 8)?.try_into().ok()?))
    };
    let magic = be32(0)?;
    let n = be32(4)? as usize;
    // Java class files share 0xcafebabe; their next word is a version > 30.
    if n == 0 || n > 30 {
        return None;
    }
    for i in 0..n {
        match magic {
            FAT_MAGIC => {
                let at = 8 + i * 20;
                if be32(at)? == cpu {
                    return Some((be32(at + 8)? as u64, be32(at + 12)? as u64));
                }
            }
            FAT_MAGIC_64 => {
                let at = 8 + i * 32;
                if be32(at)? == cpu {
                    return Some((be64(at + 8)?, be64(at + 16)?));
                }
            }
            _ => return None,
        }
    }
    None
}

/// The program to execute for `prog`: on macOS, the slice for this machine
/// of a fat `prog`, copied into `cache` (made when missing; reused while
/// `prog` keeps its size and modification time), else `prog` itself.
pub fn thin_program(prog: &Path, cache: &Path) -> PathBuf {
    if !cfg!(target_os = "macos") {
        return prog.to_path_buf();
    }
    extract_thin(prog, cache).unwrap_or_else(|| prog.to_path_buf())
}

fn extract_thin(prog: &Path, cache: &Path) -> Option<PathBuf> {
    let cpu = host_cpu_type()?;
    let mut f = std::fs::File::open(prog).ok()?;
    let meta = f.metadata().ok()?;
    let mut head = vec![0u8; 4096];
    let n = f.read(&mut head).ok()?;
    head.truncate(n);
    let (offset, size) = fat_slice(&head, cpu)?;
    if offset.checked_add(size)? > meta.len() {
        return None;
    }
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let key = crate::persist::hash128(
        format!("{}\0{}\0{mtime}\0{cpu}", prog.display(), meta.len()).as_bytes(),
    );
    let name = prog.file_name()?;
    let dir = cache.join(format!("{:016x}{:016x}", key[0], key[1]));
    let exe = dir.join(name);
    if std::fs::metadata(&exe).is_ok_and(|m| m.is_file() && m.len() == size) {
        return Some(exe);
    }
    std::fs::create_dir_all(&dir).ok()?;
    let tmp = dir.join(format!(
        ".{}.{}",
        name.to_string_lossy(),
        std::process::id()
    ));
    let ok = (|| -> std::io::Result<()> {
        f.seek(SeekFrom::Start(offset))?;
        let mut out = std::fs::File::create(&tmp)?;
        let copied = std::io::copy(&mut (&mut f).take(size), &mut out)?;
        if copied != size {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            out.set_permissions(std::fs::Permissions::from_mode(0o755))?;
        }
        out.sync_all()?;
        std::fs::rename(&tmp, &exe)
    })();
    if ok.is_err() {
        let _ = std::fs::remove_file(&tmp);
        return None;
    }
    Some(exe)
}

/// The cache for [`thin_program`]: in the user's temporary directory (per
/// user on macOS).
pub fn default_cache() -> PathBuf {
    std::env::temp_dir().join("flashtex-thin-programs")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fat(slices: &[(u32, &[u8])], wide: bool) -> Vec<u8> {
        let entry = if wide { 32 } else { 20 };
        let mut v = vec![];
        v.extend_from_slice(&(if wide { FAT_MAGIC_64 } else { FAT_MAGIC }).to_be_bytes());
        v.extend_from_slice(&(slices.len() as u32).to_be_bytes());
        let mut at = (8 + entry * slices.len()) as u64;
        let mut body = vec![];
        for (cpu, d) in slices {
            v.extend_from_slice(&cpu.to_be_bytes());
            v.extend_from_slice(&0u32.to_be_bytes());
            if wide {
                v.extend_from_slice(&at.to_be_bytes());
                v.extend_from_slice(&(d.len() as u64).to_be_bytes());
                v.extend_from_slice(&0u32.to_be_bytes());
                v.extend_from_slice(&0u32.to_be_bytes());
            } else {
                v.extend_from_slice(&(at as u32).to_be_bytes());
                v.extend_from_slice(&(d.len() as u32).to_be_bytes());
                v.extend_from_slice(&0u32.to_be_bytes());
            }
            body.extend_from_slice(d);
            at += d.len() as u64;
        }
        v.extend_from_slice(&body);
        v
    }

    #[test]
    fn finds_each_slice_of_both_header_kinds() {
        for wide in [false, true] {
            let f = fat(
                &[(CPU_TYPE_X86_64, b"intel"), (CPU_TYPE_ARM64, b"apple!")],
                wide,
            );
            let (o, n) = fat_slice(&f, CPU_TYPE_ARM64).unwrap();
            assert_eq!(&f[o as usize..(o + n) as usize], b"apple!");
            let (o, n) = fat_slice(&f, CPU_TYPE_X86_64).unwrap();
            assert_eq!(&f[o as usize..(o + n) as usize], b"intel");
            assert_eq!(fat_slice(&f, 0x0000_0012), None);
        }
        assert_eq!(fat_slice(b"#!/bin/sh\n", CPU_TYPE_ARM64), None);
        // a Java class file: 0xcafebabe, then its version
        assert_eq!(
            fat_slice(&[0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 52], CPU_TYPE_ARM64),
            None
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn copies_this_machines_slice_once() {
        let d = std::env::temp_dir().join(format!("flashtex-macho-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let mine = host_cpu_type().unwrap();
        let other = if mine == CPU_TYPE_ARM64 {
            CPU_TYPE_X86_64
        } else {
            CPU_TYPE_ARM64
        };
        let prog = d.join("biber");
        std::fs::write(
            &prog,
            fat(&[(other, b"not this one"), (mine, b"this one")], false),
        )
        .unwrap();
        let exe = thin_program(&prog, &d.join("cache"));
        assert_ne!(exe, prog);
        assert_eq!(exe.file_name().unwrap(), "biber");
        assert_eq!(std::fs::read(&exe).unwrap(), b"this one");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&exe).unwrap().permissions().mode() & 0o777,
            0o755
        );
        assert_eq!(thin_program(&prog, &d.join("cache")), exe);
        // not fat: itself
        let plain = d.join("plain");
        std::fs::write(&plain, b"#!/bin/sh\n").unwrap();
        assert_eq!(thin_program(&plain, &d.join("cache")), plain);
        let _ = std::fs::remove_dir_all(&d);
    }
}
