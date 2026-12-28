//! `flashtex_engine::sched` against the system: the priority the kernel
//! gives the engine thread while it answers a keystroke, does other work,
//! and is wanted for a keystroke while it does other work. One test, in a
//! process of its own: it takes the application's role for the process.
#![cfg(target_os = "macos")]

use flashtex_engine::sched::{self, Work};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The thread's base priority (`<mach/thread_info.h>`, `thread_extended_info`).
fn priority(thread: u32) -> i32 {
    extern "C" {
        fn thread_info(thread: u32, flavor: u32, out: *mut i32, count: *mut u32) -> i32;
    }
    const THREAD_EXTENDED_INFO: u32 = 5;
    // user time, system time (u64), cpu_usage, policy, run_state, flags,
    // sleep_time, curpri, priority, maxpriority (i32), name[64]
    const WORDS: usize = 4 + 8 + 16;
    const PRIORITY: usize = 4 + 6;
    #[repr(align(8))]
    struct Info([i32; WORDS]);
    let mut i = Info([0; WORDS]);
    let mut n = WORDS as u32;
    // SAFETY: a buffer of `n` words, as the flavor asks.
    let r = unsafe { thread_info(thread, THREAD_EXTENDED_INFO, i.0.as_mut_ptr(), &mut n) };
    assert_eq!(r, 0, "thread_info");
    i.0[PRIORITY]
}

/// Wait until the priority is what `ok` takes (a class may take effect a
/// moment later).
fn wait(thread: u32, what: &str, ok: impl Fn(i32) -> bool) {
    let t = Instant::now();
    loop {
        let p = priority(thread);
        if ok(p) {
            return;
        }
        assert!(t.elapsed() < Duration::from_secs(5), "{what}: {p}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_keystroke_raises_the_engine_from_its_other_work() {
    extern "C" {
        fn mach_thread_self() -> u32;
    }
    // A process the system itself holds down has no thread above that,
    // whatever class it asks for, so there is nothing to see. (GitHub's Mac
    // runners seem to be: a keystroke got a utility thread's 20 there.)
    // SAFETY: this thread's own port.
    let plain = priority(unsafe { mach_thread_self() });
    if plain < 31 {
        eprintln!("skipped: a plain thread here has priority {plain}, not the default 31");
        return;
    }
    // Not started by the app: nothing changes.
    std::env::remove_var(sched::APP_ENV);
    sched::start();
    assert!(!sched::on());

    std::env::set_var(sched::APP_ENV, "1");
    sched::start();
    assert!(sched::on(), "the system refused the role");
    let (tell, told) = mpsc::channel::<fn()>();
    let (say, said) = mpsc::channel();
    let engine = std::thread::spawn(move || {
        sched::engine_thread();
        // SAFETY: this thread's own port.
        say.send(unsafe { mach_thread_self() }).unwrap();
        for f in told {
            f();
        }
    });
    let t = said.recv().unwrap();
    // (31: the default priority; a user-interactive thread of an
    // application has 46 or more, a utility one 20 or less)
    wait(t, "a keystroke", |p| p > 40);
    tell.send(|| sched::set(Work::Fill)).unwrap();
    wait(t, "other work", |p| p < 31);
    tell.send(|| sched::set(Work::Rest)).unwrap();
    wait(t, "the rest of a compile", |p| p == 31);
    tell.send(|| sched::set(Work::Fill)).unwrap();
    wait(t, "other work again", |p| p < 31);
    // Two keystrokes come while it does that: raised until it has begun both.
    sched::key_waits();
    wait(t, "a keystroke waits", |p| p > 40);
    sched::key_waits();
    let begin_and_go_on = || {
        sched::key_begun();
        sched::set(Work::Fill);
    };
    tell.send(begin_and_go_on).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    wait(t, "one still waits", |p| p > 40);
    tell.send(begin_and_go_on).unwrap();
    wait(t, "none waits", |p| p < 31);
    drop(tell);
    engine.join().unwrap();
}
