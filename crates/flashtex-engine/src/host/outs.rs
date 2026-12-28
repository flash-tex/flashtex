//! The files a run reads and then rewrites (the `.aux`, the `.toc`, the
//! `.out`), as the last complete run left them, kept beside the stored
//! states (`HASH.outs`).
//!
//! A run truncates each and writes it again as it goes. A host that ends
//! meanwhile (`SIGKILL`, a crash, the power; or a quit so early that
//! `super::leave` finds no stopped run) leaves the beginning of it, and a
//! stored state that depends on the whole of it is refused: the document
//! was typeset from nothing (6 of 8 hosts killed early in a reopen). So the
//! idle save keeps their content ([`keep`]), and an open that finds only
//! beginnings of what was kept puts it back before the stored state is
//! checked ([`mend`]). It decides nothing about the stored states: every
//! check of theirs follows, on the files as they are then.

use super::{ArmRead, Key};
use crate::persist::{unsealed, Codec, Reader, Sealed};
use std::io::Write;
use std::path::{Path, PathBuf};

const MAGIC: &[u8] = b"flashtex kept outputs v1";
/// More than this is not kept (a book's are 1 to 2 MB).
const MOST: u64 = 64 << 20;

/// Each file's path, as the engine opened it, and its content.
type Kept = Vec<(String, Vec<u8>)>;

fn path_for(s0: &Path) -> PathBuf {
    s0.with_extension("outs")
}

/// Whether the read `a` at the document's start was of `content`.
fn read_as(a: &ArmRead, content: &[u8]) -> bool {
    match (a.1, a.2) {
        (Some(len), _) => len == content.len() as u64,
        // (a time: no content written again has it)
        (_, Some(_)) => false,
        _ => a.3 == crate::persist::hash128(content),
    }
}

/// Whether `now` is what a stopped rewrite of `whole` leaves: its beginning,
/// or that and blanks to its length (a run that starts at a stored state
/// writes over the old file, its end blanked: `system::BLANK_END`).
fn cut_short(now: &[u8], whole: &[u8]) -> bool {
    let end = now.iter().rposition(|b| *b != b' ').map_or(0, |i| i + 1);
    now.len() <= whole.len() && whole.starts_with(&now[..end])
}

fn belongs(kept: &Kept, key: &Key) -> bool {
    key.arm.iter().all(|a| {
        kept.iter()
            .find(|k| k.0 == a.0)
            .is_none_or(|k| read_as(a, &k.1))
    })
}

/// Keep `files` as they are now, after a complete run, beside the state
/// stored at `s0`, whose key is `key`. Nothing is kept if one is not what
/// that state's run read.
pub fn keep(s0: &Path, key: &Key, files: &[String]) -> Result<(), String> {
    let to = path_for(s0);
    let mut kept: Kept = vec![];
    let mut total = 0;
    for p in files {
        total += std::fs::metadata(p).map_or(MOST, |m| m.len());
        if total > MOST {
            break;
        }
        kept.push((
            p.clone(),
            std::fs::read(p).map_err(|e| format!("{p}: {e}"))?,
        ));
    }
    if kept.is_empty() || total > MOST || !belongs(&kept, key) {
        let _ = std::fs::remove_file(&to);
        return Ok(());
    }
    let mut b = vec![];
    MAGIC.to_vec().enc(&mut b);
    kept.enc(&mut b);
    if std::fs::read(&to).is_ok_and(|old| unsealed(&old).is_ok_and(|o| o == b)) {
        return Ok(());
    }
    let tmp = to.with_extension(format!("outs.{}.tmp", std::process::id()));
    let write = || {
        let mut f = Sealed::new(std::fs::File::create(&tmp)?, b.len() as u64);
        f.write_all(&b)?;
        f.finish()?;
        std::fs::rename(&tmp, &to)
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{}: {e}", to.display())
    })
}

/// Before the state stored at `s0`, whose key is `key`, is checked: if each
/// kept file is on disk whole or cut short, one of them cut short, and no
/// other host has the document open, those get their content back. Whether
/// any did. A file that differs in any other way leaves all as they are.
pub fn mend(s0: &Path, key: &Key) -> bool {
    let Ok(b) = std::fs::read(path_for(s0)) else {
        return false;
    };
    let read = || -> Result<Kept, String> {
        let mut r = Reader::new(unsealed(&b)?);
        if Vec::<u8>::dec(&mut r)? != MAGIC {
            return Err("not kept outputs".into());
        }
        Kept::dec(&mut r)
    };
    let Ok(kept) = read() else {
        return false;
    };
    let mut cut = vec![];
    for (p, whole) in &kept {
        match std::fs::read(p) {
            Ok(now) if now == *whole => {}
            Ok(now) if cut_short(&now, whole) => cut.push((p, whole)),
            _ => return false,
        }
    }
    if cut.is_empty() || !belongs(&kept, key) || !super::leave::alone() {
        return false;
    }
    for (p, whole) in cut {
        crate::system::file_trace(|| format!("cut short, put back: {p}"));
        if crate::system::write_whole(p, whole).is_err() {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::cut_short;

    #[test]
    fn a_beginning_with_or_without_blanks_is_cut_short_and_nothing_else() {
        let whole = b"\\relax \n\\newlabel{a}{1}\n";
        for now in [
            "",
            "\\relax \n",
            "\\relax ",
            "\\rel   ",
            "\\relax \n\\newlabel{a}{ ",
        ] {
            assert!(cut_short(now.as_bytes(), whole), "{now:?}");
        }
        for now in [
            "\\relax \n\\newlabel{b}",
            "\\relax \n\\newlabel{a}{1}\n%",
            "x",
        ] {
            assert!(!cut_short(now.as_bytes(), whole), "{now:?}");
        }
        let longer = [&whole[..8], &[b' '; 40]].concat();
        assert!(!cut_short(&longer, whole));
    }
}
