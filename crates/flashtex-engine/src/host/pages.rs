//! The pages a reopen shows at once (lane REOPEN-2).
//!
//! A reopen from the stored S₁ ladder (`host::s1`) used to typeset every
//! page again: on *Infinite Descent ×2* (1,152 pages) the open loaded its
//! rungs in half a second, then ran 472 G instructions (40 s) of fills to
//! send the pages before its last rung. Those pages are the old run's: the
//! rungs hold only if every file the run read up to them is as it read it,
//! and a run from the same state ships the same pages. So an idle save
//! now also keeps the host's pages (their display lists, the forms they
//! draw, the fonts and images they use, and the writer's span names). A
//! reopen sends them at once, marked stale. They are current once the
//! checkpoints it loads turn out to be those of the run they were kept with;
//! a document of `s1::LADDER_FILLS_BELOW` pages or more then runs no fills.
//!
//! **Files.** Beside S₁ (`HASH.s1`): `HASH.s1q`, a pack of records (each a
//! page, form, font or image, named by the hash of its bytes), to which a
//! save appends the records it does not hold yet, and `HASH.s1p`, the
//! manifest, written whole (a temporary file and a rename): the pack's
//! identity, the S₀ file's content hash, the pages it keeps and their
//! frames (`frames_hold`), the writer's names, and where each
//! record is in the pack. A save after a keystroke writes the pages that
//! changed and the manifest; when the pack holds twice the bytes the
//! manifest names, the save writes a new one.
//!
//! **Soundness.** The manifest names the pages of the run whose pages they
//! were (`pages`), with that run's page frames. A reopen uses those before
//! the checkpoint it loaded last, only when that checkpoint's frames are
//! theirs (`incr::Session::set_kept_pages`): the pages of a run cut short
//! while its rungs were written, or edited since only after that checkpoint
//! (lane reopen-fix), are as good as those of a whole save. Every record is checked against its
//! hash when read. The writer's names go back before the open loads
//! anything (`displaylist::restore_names`), so that the spans the new
//! process gives the places it loads, and every page it ships, are the
//! ones the kept pages name.

use crate::displaylist::{Body, Emitted, FontData, Names};
use crate::persist::{hash128, Codec, Reader};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MAGIC: &[u8] = b"flashtex S1 pages v2";
const PACK_MAGIC: &[u8] = b"flashtex S1 pack v1";

/// The manifest beside S₁'s `s1`.
pub fn manifest_path(s1: &Path) -> PathBuf {
    s1.with_extension("s1p")
}

/// The pack beside S₁'s `s1`.
pub fn pack_path(s1: &Path) -> PathBuf {
    s1.with_extension("s1q")
}

/// Remove the kept pages beside S₁'s `s1`.
pub fn remove(s1: &Path) {
    let _ = std::fs::remove_file(manifest_path(s1));
    let _ = std::fs::remove_file(pack_path(s1));
}

impl Codec for Names {
    fn enc(&self, w: &mut Vec<u8>) {
        self.cwd.enc(w);
        self.files.enc(w);
        self.file_paths.enc(w);
        self.spans.enc(w);
        self.retired.enc(w);
    }
    fn dec(r: &mut Reader) -> Result<Self, String> {
        Ok(Names {
            cwd: Codec::dec(r)?,
            files: Codec::dec(r)?,
            file_paths: Codec::dec(r)?,
            spans: Codec::dec(r)?,
            retired: Codec::dec(r)?,
        })
    }
}

/// Where a record is in the pack: its offset, length and hash.
type Ref = (u64, u64, [u64; 2]);

struct Manifest {
    pack: [u64; 2],
    s0_data: [u64; 2],
    pages: u64,
    frames: Vec<Frame>,
    names: Names,
    page_refs: Vec<Ref>,
    form_refs: Vec<Ref>,
    font_refs: Vec<([u8; 32], Ref)>,
    image_refs: Vec<([u8; 32], Ref)>,
}

impl Manifest {
    fn enc(&self) -> Vec<u8> {
        let mut w = vec![];
        MAGIC.to_vec().enc(&mut w);
        self.pack.enc(&mut w);
        self.s0_data.enc(&mut w);
        self.pages.enc(&mut w);
        self.frames.enc(&mut w);
        self.names.enc(&mut w);
        self.page_refs.enc(&mut w);
        self.form_refs.enc(&mut w);
        self.font_refs.enc(&mut w);
        self.image_refs.enc(&mut w);
        let h = hash128(&w);
        h.enc(&mut w);
        w
    }

    fn dec(b: &[u8]) -> Result<Manifest, String> {
        let body = b
            .len()
            .checked_sub(16)
            .map(|n| &b[..n])
            .ok_or("kept pages: a manifest too short")?;
        let mut t = Reader::new(&b[body.len()..]);
        if <[u64; 2]>::dec(&mut t)? != hash128(body) {
            return Err("kept pages: a manifest that does not make up".into());
        }
        let mut r = Reader::new(body);
        if Vec::<u8>::dec(&mut r)? != MAGIC {
            return Err("kept pages: not a manifest of this layout".into());
        }
        let m = Manifest {
            pack: Codec::dec(&mut r)?,
            s0_data: Codec::dec(&mut r)?,
            pages: Codec::dec(&mut r)?,
            frames: Codec::dec(&mut r)?,
            names: Codec::dec(&mut r)?,
            page_refs: Codec::dec(&mut r)?,
            form_refs: Codec::dec(&mut r)?,
            font_refs: Codec::dec(&mut r)?,
            image_refs: Codec::dec(&mut r)?,
        };
        if r.pos != body.len() {
            return Err("kept pages: a manifest longer than its fields".into());
        }
        Ok(m)
    }

    fn refs(&self) -> impl Iterator<Item = &Ref> {
        self.page_refs
            .iter()
            .chain(&self.form_refs)
            .chain(self.font_refs.iter().map(|(_, r)| r))
            .chain(self.image_refs.iter().map(|(_, r)| r))
    }
}

fn enc_emitted(e: &Emitted) -> Vec<u8> {
    let mut w = vec![];
    e.form.enc(&mut w);
    e.index.enc(&mut w);
    e.body.bytes().as_ref().enc(&mut w);
    e.hash.enc(&mut w);
    e.fonts.enc(&mut w);
    e.images.enc(&mut w);
    e.forms.enc(&mut w);
    e.spans.enc(&mut w);
    w
}

fn dec_emitted(b: &[u8]) -> Result<Emitted, String> {
    let mut r = Reader::new(b);
    let e = Emitted {
        form: Codec::dec(&mut r)?,
        index: Codec::dec(&mut r)?,
        body: Arc::new(Body::new(Codec::dec(&mut r)?)),
        hash: Codec::dec(&mut r)?,
        fonts: Codec::dec(&mut r)?,
        images: Codec::dec(&mut r)?,
        forms: Codec::dec(&mut r)?,
        spans: Codec::dec(&mut r)?,
    };
    (r.pos == b.len())
        .then_some(e)
        .ok_or_else(|| "kept pages: a page longer than its fields".into())
}

fn enc_font(f: &FontData) -> Vec<u8> {
    let mut w = vec![];
    f.format.enc(&mut w);
    f.info.enc(&mut w);
    f.program.as_ref().enc(&mut w);
    f.problem.enc(&mut w);
    w
}

fn dec_font(b: &[u8]) -> Result<FontData, String> {
    let mut r = Reader::new(b);
    let f = FontData {
        format: Codec::dec(&mut r)?,
        info: Codec::dec(&mut r)?,
        program: Arc::new(Codec::dec(&mut r)?),
        problem: Codec::dec(&mut r)?,
    };
    (r.pos == b.len())
        .then_some(f)
        .ok_or_else(|| "kept pages: a font longer than its fields".into())
}

/// What a save keeps (taken on the engine thread: the host's pages and
/// forms, and the writer's names and resources they use), written by
/// [`Save::write`] on the writer thread.
pub struct Save {
    pub s0_data: [u64; 2],
    /// The pages kept (all the run shipped), and their frames.
    pub pages: usize,
    pub frames: Vec<Frame>,
    pub names: Names,
    pub page_list: Vec<Emitted>,
    pub forms: Vec<Emitted>,
    pub fonts: Vec<([u8; 32], FontData)>,
    pub images: Vec<([u8; 32], String)>,
}

/// A page's frame: its PDF bytes' hash and length (`incr::Session`'s pages).
pub type Frame = ([u64; 2], u64);

/// Whether the kept pages' frames (`kept`) begin with the `at.0` that hash
/// to `at.1` ([`frames_hash`]).
pub fn frames_hold(kept: &[Frame], at: (usize, [u64; 2])) -> bool {
    kept.get(..at.0).is_some_and(|f| frames_hash(f) == at.1)
}

/// The hash of page frames, in order.
pub fn frames_hash(frames: &[Frame]) -> [u64; 2] {
    let mut w = Vec::with_capacity(frames.len() * 24);
    for f in frames {
        f.enc(&mut w);
    }
    hash128(&w)
}

/// Bytes written by a save: the pack's and the manifest's.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Written {
    pub pack: u64,
    pub manifest: u64,
    /// The pack was written whole (a new one).
    pub new_pack: bool,
}

impl Save {
    /// Write the kept pages beside S₁'s `s1`: the records the pack does not
    /// hold, appended (or a new pack), then the manifest. `cancel`: a newer
    /// save of these files supersedes this one (it stops before the
    /// manifest, which names only records the pack holds).
    pub fn write(self, s1: &Path, cancel: &dyn Fn() -> bool) -> Result<Written, String> {
        let (mp, pp) = (manifest_path(s1), pack_path(s1));
        // (every record, by hash, in the manifest's order)
        let mut recs: Vec<(Vec<u8>, [u64; 2])> = vec![];
        let mut by_hash: std::collections::HashMap<[u64; 2], usize> = Default::default();
        let mut add = |b: Vec<u8>| -> usize {
            let h = hash128(&b);
            *by_hash.entry(h).or_insert_with(|| {
                recs.push((b, h));
                recs.len() - 1
            })
        };
        let pages: Vec<usize> = self.page_list.iter().map(|e| add(enc_emitted(e))).collect();
        let forms: Vec<usize> = self.forms.iter().map(|e| add(enc_emitted(e))).collect();
        let fonts: Vec<([u8; 32], usize)> = self
            .fonts
            .iter()
            .map(|(k, f)| (*k, add(enc_font(f))))
            .collect();
        let images: Vec<([u8; 32], usize)> = self
            .images
            .iter()
            .map(|(k, i)| (*k, add(i.as_bytes().to_vec())))
            .collect();
        // (what the pack holds: by the manifest, if its pack is this one)
        let old = std::fs::read(&mp)
            .ok()
            .and_then(|b| Manifest::dec(&b).ok())
            .filter(|m| pack_id(&pp) == Some(m.pack));
        let pack_len = std::fs::metadata(&pp).map(|m| m.len()).unwrap_or(0);
        let mut held: std::collections::HashMap<[u64; 2], Ref> = Default::default();
        if let Some(m) = &old {
            for r in m.refs() {
                if r.0 + r.1 <= pack_len {
                    held.insert(r.2, *r);
                }
            }
        }
        let used: u64 = recs.iter().map(|(b, _)| b.len() as u64).sum();
        let fresh: u64 = recs
            .iter()
            .filter(|(_, h)| !held.contains_key(h))
            .map(|(b, _)| b.len() as u64)
            .sum();
        // (a new pack when there is none, or when it would hold twice the
        // bytes the manifest names)
        let whole = old.is_none() || pack_len + fresh > 2 * used.max(1 << 20);
        let mut refs: Vec<Ref> = Vec::with_capacity(recs.len());
        let mut written = Written {
            new_pack: whole,
            ..Written::default()
        };
        let pack = if whole {
            let id = hash128(
                format!(
                    "{}.{}.{used}",
                    std::process::id(),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_nanos())
                        .unwrap_or(0)
                )
                .as_bytes(),
            );
            let mut out = Vec::with_capacity(used as usize + 64);
            out.extend_from_slice(PACK_MAGIC);
            id.enc(&mut out);
            for (b, h) in &recs {
                refs.push((out.len() as u64, b.len() as u64, *h));
                out.extend_from_slice(b);
            }
            if cancel() {
                return Err("superseded".into());
            }
            write_whole(&pp, &out)?;
            written.pack = out.len() as u64;
            id
        } else {
            let mut out = vec![];
            let mut at = pack_len;
            for (b, h) in &recs {
                match held.get(h) {
                    Some(r) => refs.push(*r),
                    None => {
                        refs.push((at, b.len() as u64, *h));
                        at += b.len() as u64;
                        out.extend_from_slice(b);
                    }
                }
            }
            if cancel() {
                return Err("superseded".into());
            }
            if !out.is_empty() {
                let err = |e: std::io::Error| format!("{}: {e}", pp.display());
                // (read too: Windows locks only a handle that may read
                // or write, which an append-only one may not)
                let mut f = std::fs::OpenOptions::new()
                    .read(true)
                    .append(true)
                    .open(&pp)
                    .map_err(err)?;
                // (another process's save appends under the same lock, so
                // the length checked is the one written at. An append whose
                // manifest was never written leaves the pack longer than the
                // manifest says: what is past its records is never named.)
                f.lock().map_err(err)?;
                if f.metadata().map_err(err)?.len() != pack_len {
                    return Err("kept pages: the pack changed under the save".into());
                }
                f.write_all(&out).map_err(err)?;
                f.sync_data().map_err(err)?;
            }
            written.pack = out.len() as u64;
            old.as_ref().unwrap().pack
        };
        let m = Manifest {
            pack,
            s0_data: self.s0_data,
            pages: self.pages as u64,
            frames: self.frames,
            names: self.names,
            page_refs: pages.iter().map(|&i| refs[i]).collect(),
            form_refs: forms.iter().map(|&i| refs[i]).collect(),
            font_refs: fonts.iter().map(|&(k, i)| (k, refs[i])).collect(),
            image_refs: images.iter().map(|&(k, i)| (k, refs[i])).collect(),
        };
        let b = m.enc();
        // (the same as the one there: a save with nothing changed writes
        // nothing)
        if std::fs::read(&mp).ok().as_deref() != Some(&b[..]) {
            write_whole(&mp, &b)?;
            written.manifest = b.len() as u64;
        }
        Ok(written)
    }
}

/// Write `b` to `p` whole: a temporary file of its own, synced, renamed.
fn write_whole(p: &Path, b: &[u8]) -> Result<(), String> {
    let tmp = p.with_extension(format!(
        "{}.{}.tmp",
        p.extension().and_then(|e| e.to_str()).unwrap_or(""),
        std::process::id()
    ));
    let r = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(b)?;
        f.sync_all()?;
        std::fs::rename(&tmp, p)
    })();
    if let Err(e) = r {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{}: {e}", p.display()));
    }
    Ok(())
}

/// The identity a pack's header names (`None`: no pack, or another file).
fn pack_id(p: &Path) -> Option<[u64; 2]> {
    use std::io::Read as _;
    let mut b = vec![0u8; PACK_MAGIC.len() + 16];
    std::fs::File::open(p).ok()?.read_exact(&mut b).ok()?;
    if &b[..PACK_MAGIC.len()] != PACK_MAGIC {
        return None;
    }
    <[u64; 2]>::dec(&mut Reader::new(&b[PACK_MAGIC.len()..])).ok()
}

/// A manifest read at a reopen. The host reads its pages next
/// ([`Head::pages()`]), then puts its names back.
pub struct Head {
    pub s0_data: [u64; 2],
    /// The pages kept and their frames.
    pub pages: usize,
    pub frames: Vec<Frame>,
    pub names: Names,
    m: Manifest,
    pack: PathBuf,
}

/// The kept pages, forms and resources (`Head::pages`).
pub struct Kept {
    pub pages: Vec<Emitted>,
    pub forms: Vec<Emitted>,
    pub fonts: Vec<([u8; 32], FontData)>,
    pub images: Vec<([u8; 32], String)>,
}

/// The manifest beside S₁'s `s1` (`Err`: none, or not one that holds).
pub fn read_head(s1: &Path) -> Result<Head, String> {
    let mp = manifest_path(s1);
    let b = std::fs::read(&mp).map_err(|e| format!("{}: {e}", mp.display()))?;
    let m = Manifest::dec(&b)?;
    let pp = pack_path(s1);
    if pack_id(&pp) != Some(m.pack) {
        return Err("kept pages: the pack is another".into());
    }
    if m.page_refs.len() as u64 != m.pages || m.frames.len() as u64 != m.pages {
        return Err("kept pages: a manifest that does not add up".into());
    }
    Ok(Head {
        s0_data: m.s0_data,
        pages: m.pages as usize,
        frames: m.frames.clone(),
        names: m.names.clone(),
        m,
        pack: pp,
    })
}

impl Head {
    /// Read the records the manifest names, each checked against its hash.
    /// Damaged ones go, or the next saves would name them again
    /// ([`Save::write`] writes only the records the manifest does not have).
    pub fn pages(&self) -> Result<Kept, String> {
        self.read_pages().inspect_err(|_| {
            let _ = std::fs::remove_file(self.pack.with_extension("s1p"));
            let _ = std::fs::remove_file(&self.pack);
        })
    }

    fn read_pages(&self) -> Result<Kept, String> {
        let map = crate::os::MappedFile::open(&self.pack.to_string_lossy())?;
        let bytes = map.bytes();
        let get = |r: &Ref| -> Result<&[u8], String> {
            let b = bytes
                .get(r.0 as usize..(r.0 + r.1) as usize)
                .ok_or("kept pages: the pack is short")?;
            if hash128(b) != r.2 {
                return Err("kept pages: a record that does not make up".into());
            }
            Ok(b)
        };
        let m = &self.m;
        let pages = m
            .page_refs
            .iter()
            .map(|r| get(r).and_then(dec_emitted))
            .collect::<Result<Vec<_>, _>>()?;
        if pages
            .iter()
            .enumerate()
            .any(|(i, e)| e.form || e.index as usize != i)
        {
            return Err("kept pages: a page out of place".into());
        }
        let forms = m
            .form_refs
            .iter()
            .map(|r| get(r).and_then(dec_emitted))
            .collect::<Result<Vec<_>, _>>()?;
        if forms.iter().any(|e| !e.form) {
            return Err("kept pages: a form that is not one".into());
        }
        let fonts = m
            .font_refs
            .iter()
            .map(|(k, r)| get(r).and_then(dec_font).map(|f| (*k, f)))
            .collect::<Result<Vec<_>, _>>()?;
        let images = m
            .image_refs
            .iter()
            .map(|(k, r)| {
                get(r).and_then(|b| {
                    String::from_utf8(b.to_vec())
                        .map(|s| (*k, s))
                        .map_err(|e| e.to_string())
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Kept {
            pages,
            forms,
            fonts,
            images,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(i: u32, text: &[u8]) -> Emitted {
        Emitted {
            form: false,
            index: i,
            body: Arc::new(Body::new(text.to_vec())),
            hash: [i as u8; 32],
            fonts: vec![(3, [7; 32])],
            images: vec![],
            forms: vec![1],
            spans: vec![1, 2, i + 3],
        }
    }

    fn save(texts: &[&[u8]]) -> Save {
        Save {
            s0_data: [1, 2],
            pages: texts.len(),
            frames: (0..texts.len() as u64).map(|i| ([3, i], 4)).collect(),
            names: Names {
                cwd: "/d".into(),
                files: vec![b"a.tex".to_vec()],
                file_paths: vec!["/d/a.tex".into()],
                spans: vec![(1, 1), (1, 2)],
                retired: vec![],
            },
            page_list: texts
                .iter()
                .enumerate()
                .map(|(i, t)| page(i as u32, t))
                .collect(),
            forms: vec![Emitted {
                form: true,
                ..page(1, b"form")
            }],
            fonts: vec![(
                [7; 32],
                FontData {
                    info: "{\"a\":1}".into(),
                    program: Arc::new(vec![9; 3000]),
                    format: "type1".into(),
                    problem: None,
                },
            )],
            images: vec![([5; 32], "{\"w\":2}".into())],
        }
    }

    fn texts(k: &Kept) -> Vec<Vec<u8>> {
        k.pages.iter().map(|e| e.body.bytes().to_vec()).collect()
    }

    /// A save appends only the pages that changed; a reopen reads back
    /// what the last save kept; a pack that grew to twice what the manifest
    /// names is written anew.
    #[test]
    fn a_save_appends_what_changed_and_a_reopen_reads_the_last() {
        let d = std::env::temp_dir().join(format!("flashtex-pages-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let s1 = d.join("x.s1");
        let big = vec![b'p'; 300_000];
        let w1 = save(&[&big, b"two", b"three"])
            .write(&s1, &|| false)
            .unwrap();
        assert!(w1.new_pack);
        let w2 = save(&[&big, b"TWO", b"three"])
            .write(&s1, &|| false)
            .unwrap();
        assert!(!w2.new_pack, "{w2:?}");
        let same = save(&[&big, b"TWO", b"three"])
            .write(&s1, &|| false)
            .unwrap();
        assert_eq!(same, Written::default(), "nothing changed, nothing written");
        assert!(w2.pack < 1000, "only the changed page appended: {w2:?}");
        let h = read_head(&s1).unwrap();
        assert_eq!((h.pages, h.s0_data), (3, [1, 2]));
        let at = |n: u64, len| {
            let f: Vec<Frame> = (0..n).map(|i| ([3, i], len)).collect();
            (f.len(), frames_hash(&f))
        };
        assert!(frames_hold(&h.frames, at(2, 4)) && frames_hold(&h.frames, at(3, 4)));
        assert!(!frames_hold(&h.frames, at(2, 5)) && !frames_hold(&h.frames, at(4, 4)));
        assert_eq!(h.names.spans, vec![(1, 1), (1, 2)]);
        let k = h.pages().unwrap();
        assert_eq!(
            texts(&k),
            vec![big.clone(), b"TWO".to_vec(), b"three".to_vec()]
        );
        assert_eq!(k.pages[2].spans, vec![1, 2, 5]);
        assert_eq!(k.forms.len(), 1);
        assert_eq!(k.fonts[0].1.program.len(), 3000);
        assert_eq!(k.images[0].1, "{\"w\":2}");
        // (a page of other bytes each time: the pack outgrows the cap)
        let mut grew = false;
        for i in 0..40 {
            let other = vec![i as u8; 300_000];
            let w = save(&[&other, b"two"]).write(&s1, &|| false).unwrap();
            grew |= w.new_pack;
        }
        assert!(
            grew,
            "a new pack once the old one was twice the bytes named"
        );
        let len = std::fs::metadata(pack_path(&s1)).unwrap().len();
        assert!(len <= 2 * 1_400_000, "{len}");
        let k = read_head(&s1).unwrap().pages().unwrap();
        assert_eq!(texts(&k)[0], vec![39u8; 300_000]);
        // a record changed on disk is refused
        let mut b = std::fs::read(pack_path(&s1)).unwrap();
        let n = b.len();
        b[n - 1] ^= 1;
        std::fs::write(pack_path(&s1), b).unwrap();
        assert!(read_head(&s1).unwrap().pages().is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
