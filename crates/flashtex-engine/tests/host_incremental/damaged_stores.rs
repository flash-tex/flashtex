//! Lane robust-host: what a host stored for the next opening of a document
//! (`--s0-cache`), damaged while no host ran. Whatever became of a file, the
//! reopen gives the pages of a from-scratch compile, and a damaged file is
//! dropped, never believed.
use super::*;

/// The project, output and cache folders of the S₁ tests' document, stored
/// with a ladder and its pages by a host that is gone.
struct Kept {
    base: PathBuf,
    proj: PathBuf,
    out: PathBuf,
    cache: PathBuf,
}

const LADDER: (&str, &str) = ("FLASHTEX_S1_LADDER", "3");

impl Kept {
    fn new(name: &str) -> Kept {
        let base = common::fresh_dir(name);
        let _ = std::fs::remove_dir_all(&base);
        let k = Kept {
            proj: base.join("proj"),
            out: base.join("out"),
            cache: base.join("s0"),
            base,
        };
        std::fs::create_dir_all(&k.proj).unwrap();
        std::fs::create_dir_all(&k.out).unwrap();
        let (main, side) = s1_doc();
        std::fs::write(k.proj.join("main.tex"), main).unwrap();
        std::fs::write(k.proj.join("side.tex"), side).unwrap();
        s1_store_env(&k.proj, &k.out, &k.cache, "dsa", &[LADDER]);
        for d in ["proj", "out", "s0"] {
            copy_dir(&k.base.join(d), &k.base.join("bak").join(d));
        }
        k
    }

    fn put_back(&self) {
        for d in ["proj", "out", "s0"] {
            let _ = std::fs::remove_dir_all(self.base.join(d));
            copy_dir(&self.base.join("bak").join(d), &self.base.join(d));
        }
    }

    /// The stored files whose extension starts with `ext`, in order.
    fn files(&self, ext: &str) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(&self.cache)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .and_then(|x| x.to_str())
                    .is_some_and(|x| x.starts_with(ext) && x != "tmp")
            })
            .collect();
        v.sort();
        v
    }

    fn host(&self, name: &str, env: &[(&str, &str)]) -> Host {
        let mut e = vec![("FLASHTEX_S0_CACHE", self.cache.to_str().unwrap()), LADDER];
        e.extend_from_slice(env);
        start_host_env(name, &e)
    }
}

/// A small generator of its own (xorshift): the same damage every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// One byte of each kind of stored file changed, a block of it zeroed or its
/// end cut off, at random places (`FLASHTEX_DAMAGE_ROUNDS`, one round;
/// `FLASHTEX_DAMAGE_SEED`): the reopen says so (S₀ and the rungs) and its
/// pages are a from-scratch compile's.
#[test]
fn a_reopen_from_damaged_files_equals_a_scratch_compile() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let var = |n: &str| std::env::var(n).ok().and_then(|v| v.parse::<u64>().ok());
    let rounds = var("FLASHTEX_DAMAGE_ROUNDS").unwrap_or(1);
    let mut dice = Dice(var("FLASHTEX_DAMAGE_SEED").unwrap_or(0x5EED) | 1);
    let k = Kept::new("flashtex-host-damaged");
    let scratch = start_host("dss");
    let mut n = 0;
    for _ in 0..rounds {
        for ext in ["s0", "s1r", "s1m", "s1p", "s1q"] {
            k.put_back();
            let files = k.files(ext);
            assert!(!files.is_empty(), "no .{ext} was stored");
            let p = &files[dice.below(files.len())];
            let mut d = std::fs::read(p).unwrap();
            let at = dice.below(d.len());
            let how = ["a byte changed", "a block of zeros", "cut short"][dice.below(3)];
            match how {
                "a byte changed" => d[at] ^= 1 << dice.below(8),
                "a block of zeros" => {
                    let at = at & !4095;
                    let end = (at + 4096).min(d.len());
                    // (what was zeros is no damage)
                    d[at] ^= 1;
                    d[at + 1..end].fill(0);
                }
                _ => d.truncate(at),
            }
            std::fs::write(p, &d).unwrap();
            let what = format!("{} at {at}: {how}", p.display());
            n += 1;
            let host = k.host(&format!("ds{n}"), &[]);
            let mut c = Client::connect(&host.1).unwrap();
            let (mut view, mut id) = (View::default(), 0);
            let o = s1_compile_until_unchanged(&mut c, &mut view, &k.proj, &k.out, &mut id);
            match ext {
                // (S₀'s own message, or that the file has no header)
                "s0" => assert!(o.done.str_field("s0_error").is_some(), "{what}: {}", o.done),
                // (another rung may serve, or the single S₁)
                "s1r" => {
                    let name = p.extension().unwrap().to_str().unwrap();
                    let page: i64 = name["s1r".len()..].parse().unwrap();
                    assert_ne!(
                        o.done.int_field("s1_pages"),
                        Some(page),
                        "{what}: {}",
                        o.done
                    )
                }
                _ => {}
            }
            let (p2, o2) = snapshot(&k.base, &k.proj, &k.out, &format!("x{n}"));
            compare_with_scratch(
                &scratch.1, &view, &k.proj, &k.out, &p2, &o2, "main.tex", &what,
            );
            let _ = c.bye();
        }
    }
    let _ = std::fs::remove_dir_all(&k.base);
}

/// A panic of the engine thread ends the host at once, as a fault does: the
/// app starts another. (The thread alone ended, and the client waited for a
/// `DONE` that never came.) It came before the compile from the stored files
/// was done, so the next host does not open them again: it drops them.
#[cfg(unix)]
#[test]
fn a_crash_on_stored_files_ends_the_host_and_the_next_drops_them() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let k = Kept::new("flashtex-host-crash");
    let scratch = start_host("crs");
    // a panic of the engine, then a fault
    for (n, crash) in ["1", "-1"].into_iter().enumerate() {
        k.put_back();
        let mut host = k.host(&format!("cra{n}"), &[("FLASHTEX_HOST_PANIC", crash)]);
        let mut c = Client::connect(&host.1).unwrap();
        let mut r = req(1, &k.proj, &k.out, "main.tex");
        r.viewport = Some(S1_VIEW);
        c.compile(&r).unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        let status = loop {
            if let Some(s) = host.0.try_wait().unwrap() {
                break s;
            }
            assert!(
                Instant::now() < deadline,
                "the host still runs without its engine"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(!status.success(), "{status}");
        assert_eq!(k.files("bad").len(), 1, "the crash left no mark");
        let host = k.host(&format!("crb{n}"), &[]);
        let mut c = Client::connect(&host.1).unwrap();
        let (mut view, mut id) = (View::default(), 0);
        let o = s1_compile_until_unchanged(&mut c, &mut view, &k.proj, &k.out, &mut id);
        assert_eq!(o.done.str_field("mode"), Some("cold"), "{}", o.done);
        assert!(k.files("bad").is_empty(), "the mark is still there");
        let (p2, o2) = snapshot(&k.base, &k.proj, &k.out, &format!("x{n}"));
        compare_with_scratch(
            &scratch.1,
            &view,
            &k.proj,
            &k.out,
            &p2,
            &o2,
            "main.tex",
            "after the crash",
        );
        let _ = c.bye();
    }
    let _ = std::fs::remove_dir_all(&k.base);
}

/// A host that ends while a document reopens, other than by a crash, keeps
/// the stored files: the app quit (nobody reads the host's messages, and
/// `eprintln!` panics), the project closed, the app or the system stopped it.
/// The next open uses them, though the run had begun to rewrite the `.aux`
/// it reads (`host::outs`).
#[cfg(unix)]
#[test]
fn a_quit_during_a_reopen_keeps_the_stored_files() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let k = Kept::new("flashtex-host-quit");
    let scratch = start_host("qus");
    let ends = [
        ("app gone", 20),
        ("closed", 0),
        ("closed", 20),
        ("TERM", 60),
        ("KILL", 20),
        ("KILL", 60),
        ("KILL", 120),
        ("KILL", 200),
    ];
    for (n, (how, after)) in ends.into_iter().enumerate() {
        k.put_back();
        let sock = PathBuf::from(format!("/tmp/fth-{}-quit{n}.sock", std::process::id()));
        let mut child = Command::new(env!("CARGO_BIN_EXE_flashtex-host"))
            .args(["--once", "--socket", sock.to_str().unwrap()])
            .env("FLASHTEX_POOL", pool())
            .env("FLASHTEX_FORMATS", fmt_dir())
            .env("SOURCE_DATE_EPOCH", "0")
            .env("FORCE_SOURCE_DATE", "1")
            .env("FLASHTEX_S0_CACHE", &k.cache)
            .env(LADDER.0, LADDER.1)
            // (the engine says something in every reopen)
            .env("FLASHTEX_INCR_DEBUG", "1")
            .stdout(Stdio::piped())
            .stderr(if how == "app gone" {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .spawn()
            .unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        while !line.contains("listening") {
            line.clear();
            assert_ne!(out.read_line(&mut line).unwrap(), 0, "{how}: no host");
        }
        let err = child.stderr.take();
        let mut host = Host(child, sock);
        let mut c = Client::connect(&host.1).unwrap();
        if how == "app gone" {
            drop((out, err));
        }
        let mut r = req(1, &k.proj, &k.out, "main.tex");
        r.viewport = Some(S1_VIEW);
        c.compile(&r).unwrap();
        std::thread::sleep(Duration::from_millis(after));
        match how {
            "TERM" | "KILL" => {
                let pid = host.0.id().to_string();
                let sent = Command::new("kill")
                    .args([&format!("-{how}"), &pid])
                    .status();
                assert!(sent.unwrap().success());
            }
            // (its socket goes last: the message comes while the engine works)
            "app gone" => {
                let t = Instant::now();
                while host.0.try_wait().unwrap().is_none() && t.elapsed().as_secs() < 10 {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            _ => {}
        }
        drop(c);
        host.0.wait().unwrap();
        // (with no mark, the next host opens them: `drop_suspects`)
        assert!(k.files("bad").is_empty(), "{how}: marked as a crash");
        for ext in ["s0", "s1r", "s1p", "s1q"] {
            assert!(!k.files(ext).is_empty(), "{how}: the .{ext} is gone");
        }
        let host = k.host(&format!("qu{n}"), &[]);
        let mut c = Client::connect(&host.1).unwrap();
        let (mut view, mut id) = (View::default(), 0);
        let o = s1_compile_until_unchanged(&mut c, &mut view, &k.proj, &k.out, &mut id);
        let what = format!("{how} after {after} ms");
        assert_ne!(o.done.str_field("mode"), Some("cold"), "{what}: {}", o.done);
        let (p2, o2) = snapshot(&k.base, &k.proj, &k.out, &format!("q{n}"));
        compare_with_scratch(
            &scratch.1, &view, &k.proj, &k.out, &p2, &o2, "main.tex", &what,
        );
        let _ = c.bye();
    }
    let _ = std::fs::remove_dir_all(&k.base);
}
