// Tests of `system::list_stamped` (`command_scene`'s listing, #2877): on
// macOS its bulk read must give the stamps `disk_stamp` gives, or a restore
// would take every file as changed (or miss a change).

use super::*;

#[test]
fn listed_stamps_are_disk_stamps() {
    let d = std::env::temp_dir().join(format!("flashtex-scene-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("sub")).unwrap();
    std::fs::write(d.join("a.tex"), "one").unwrap();
    std::fs::write(d.join("empty"), "").unwrap();
    std::fs::write(d.join("sub/b.txt"), vec![b'x'; 70_000]).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(d.join("a.tex"), d.join("link.tex")).unwrap();
    // (and a real tree: this crate's sources)
    let src = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
    for dir in [d.to_str().unwrap(), src] {
        let join = |n: &str| format!("{dir}/{n}");
        let got = list_stamped(dir, &join, 100_000).unwrap();
        let mut names: Vec<&str> = got.iter().map(|e| e.name.as_str()).collect();
        names.sort();
        let mut want: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        want.sort();
        assert_eq!(names, want, "{dir}");
        for e in &got {
            let p = join(&e.name);
            let is_dir = std::fs::symlink_metadata(&p).unwrap().is_dir();
            assert_eq!(e.is_dir, is_dir, "{p}");
            if !is_dir {
                assert_eq!(e.stamp, disk_stamp(&p), "{p}");
            } else {
                let id = crate::os::file_id(&std::fs::metadata(&p).unwrap());
                assert_eq!(e.id, id, "{p}");
            }
        }
        assert!(list_stamped(dir, &join, 1).is_none() || got.len() <= 1);
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// A file rewritten in place with the same length within its file system's
/// time granularity keeps its stamp (here: its modification time is put
/// back, as HFS+'s whole seconds would leave it); the scenes' hashes of
/// such files still show the command's change. One rewritten long ago is
/// not hashed (its stamp shows a rewrite).
#[test]
fn a_same_stamp_rewrite_is_a_change() {
    let d = std::env::temp_dir().join(format!("flashtex-samestamp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join("val.tex");
    let ps = p.to_string_lossy().into_owned();
    let now = std::time::SystemTime::now();
    let whole = std::time::UNIX_EPOCH
        + std::time::Duration::from_secs(
            now.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs(),
        );
    let scene = |hash: bool| {
        let st = disk_stamp(&ps).unwrap();
        Scene {
            files: [(ps.clone(), st)].into_iter().collect(),
            full: true,
            hashes: if hash {
                vec![(ps.clone(), disk_hash(&ps).unwrap())]
            } else {
                vec![]
            },
        }
    };
    let set = |text: &str, t: std::time::SystemTime| {
        let f = std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .create(true)
            .open(&p)
            .unwrap();
        std::io::Write::write_all(&mut &f, text.as_bytes()).unwrap();
        f.set_modified(t).unwrap();
    };
    set("one", whole);
    assert!(ambiguous(whole, now));
    let before = scene(true);
    set("two", whole);
    let after = scene(false);
    assert_eq!(before.files, after.files, "the stamp is kept");
    let ch = scene_changes(before, after);
    assert_eq!(ch.len(), 1);
    assert_eq!(ch[0].path, ps);
    // (unchanged bytes: no change)
    let before = scene(true);
    assert!(scene_changes(before, scene(false)).is_empty());
    // a modification time well before now, with or without a fraction of a
    // second, is not ambiguous; one just now with a fraction is
    let old = now - std::time::Duration::from_secs(5);
    assert!(!ambiguous(old, now));
    assert!(!ambiguous(
        now - std::time::Duration::from_millis(300) + std::time::Duration::from_nanos(1),
        now
    ));
    assert!(ambiguous(now - std::time::Duration::from_millis(10), now));
    assert!(ambiguous(now + std::time::Duration::from_secs(1), now));
    let _ = std::fs::remove_dir_all(&d);
}
