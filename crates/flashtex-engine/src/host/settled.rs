//! A stored S₀'s key signatures, taken by a check once the output directory
//! settled (lane speed-3).
//!
//! S₀'s file keeps the signatures its run took. The run writes the output
//! directory its lookups depend on (the `.aux`, the `.toc`, the PDF) after
//! taking them, and a signature taken within the racy window of a change
//! equals nothing (`StatSig::racy`). So a reopen found S₀'s directories
//! changed, made every lookup of the preamble again in kpathsea (beamer: 233
//! lookups, 26 ms of a 151 ms first page) and checked racy files by content.
//!
//! The host, idle, checks S₀'s key again (`incr::Session::refresh_s0_key`,
//! `Key::check_refresh`) until every signature it holds is settled (not
//! racy), and stores them beside S₀ (`<S₀>.sigs`). A reopen gives S₀'s key
//! those signatures before checking it ([`apply`]) when the key, less its
//! signatures ([`key_tag`]), is the one they were taken for. Each was taken
//! before the check that found what it stands for unchanged, as the
//! session's own refreshed signatures are: a reopen that finds the same
//! signature finds the same state, and a reopen that finds another checks
//! as before.

use super::s1::key_tag;
use super::Key;
use crate::persist::{Codec, Reader};
use crate::system::StatSig;
use std::path::{Path, PathBuf};

const MAGIC: &[u8] = b"flashtex S0 sigs v1";

/// The signatures of a key's files, prefixes and directories, in its order.
pub type Sigs = (Vec<StatSig>, Vec<StatSig>, Vec<StatSig>);

/// `key`'s signatures.
pub fn of(key: &Key) -> Sigs {
    (
        key.files.iter().map(|f| f.2).collect(),
        key.prefixes.iter().map(|p| p.3).collect(),
        key.dirs.iter().map(|d| d.1).collect(),
    )
}

/// Whether none of `key`'s signatures is racy (each equals the same
/// signature taken later, the file unchanged).
pub fn settled(key: &Key) -> bool {
    key.files.iter().all(|f| !f.2.racy)
        && key.prefixes.iter().all(|p| !p.3.racy)
        && key.dirs.iter().all(|d| !d.1.racy)
}

/// Where the signatures of the S₀ stored at `s0` go.
pub fn path_for(s0: &Path) -> PathBuf {
    s0.with_extension("sigs")
}

/// Store `key`'s signatures at `path` (whole or not at all: a temporary
/// file renamed over it).
pub fn write(path: &Path, key: &Key) -> Result<(), String> {
    let mut b = vec![];
    MAGIC.to_vec().enc(&mut b);
    key_tag(key).enc(&mut b);
    of(key).enc(&mut b);
    let tmp = path.with_extension("sigs.tmp");
    std::fs::write(&tmp, &b).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Give `key` the signatures stored at `path`, if they were taken for it
/// (its tag, and as many of each); whether it did.
pub fn apply(path: &Path, key: &mut Key) -> bool {
    let Ok(b) = std::fs::read(path) else {
        return false;
    };
    let mut r = Reader::new(&b);
    let read = (|| -> Result<([u64; 2], Sigs), String> {
        if Vec::<u8>::dec(&mut r)? != MAGIC {
            return Err("not a signatures file".into());
        }
        Ok((<[u64; 2]>::dec(&mut r)?, Sigs::dec(&mut r)?))
    })();
    let Ok((tag, (f, p, d))) = read else {
        return false;
    };
    if f.len() != key.files.len()
        || p.len() != key.prefixes.len()
        || d.len() != key.dirs.len()
        || tag != key_tag(key)
    {
        return false;
    }
    for (x, s) in key.files.iter_mut().zip(f) {
        x.2 = s;
    }
    for (x, s) in key.prefixes.iter_mut().zip(p) {
        x.3 = s;
    }
    for (x, s) in key.dirs.iter_mut().zip(d) {
        x.1 = s;
    }
    true
}
