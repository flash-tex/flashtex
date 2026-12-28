//! What each of the host's threads is worth to the system's scheduler
//! (macOS QoS; elsewhere all of this does nothing).
//!
//! The page a keystroke edits and the pages in the window are what the user
//! waits for: they run as user-interactive work. What the same compile does
//! after them (the pages below, the `.aux` passes) runs at the default
//! priority: as utility work it could take seconds on a busy Mac, with the
//! pages below still stale. The pages of a newly opened document that the
//! window does not show, the preparation for the next keystroke, saves, tools
//! and exports run as utility work, which leaves the cores to the user's
//! other programs. The preparation at a place the user has just gone to
//! (`incr::Session::attend`) is user-interactive: the first key there may
//! wait for it.
//!
//! macOS takes a thread's user-interactive class only in a process with an
//! application's role. Without one the request succeeds and changes nothing:
//! the thread keeps the default priority, and shares the cores evenly with
//! any build that runs. So the host the app starts asks for that role
//! ([`APP_ENV`]); the command line and the tests do not, and there none of
//! this applies.
//!
//! The engine thread does the compiles, the preparations and part of the
//! saves, one after the other. While it does one of the later kinds a busy
//! Mac may give it no core for long, so it could not see that a keystroke
//! has come: the thread that receives the keystroke
//! raises it ([`key_waits`]) until it has begun that keystroke's compile
//! ([`key_begun`]).

/// Set (to `1`) by the app for the host it starts.
pub const APP_ENV: &str = "FLASHTEX_HOST_APP";

/// Set by such a host for an engine it runs as a child (an export, a pass
/// of a settled one).
#[cfg(target_os = "macos")]
const CHILD_ENV: &str = "FLASHTEX_CHILD_FILL";

/// What a thread's work is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Work {
    /// Something the user waits for: a keystroke, the pages in view, the
    /// preparation where the user has just gone.
    Key,
    /// The rest of a keystroke's compile, once those pages are out.
    Rest,
    /// Anything else.
    Fill,
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{Work, APP_ENV, CHILD_ENV};
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use std::sync::Mutex;

    // <sys/qos.h>
    const USER_INTERACTIVE: u32 = 0x21;
    const DEFAULT: u32 = 0x15;
    const UTILITY: u32 = 0x11;
    // <mach/task_policy.h>
    const TASK_CATEGORY_POLICY: u32 = 1;
    const TASK_DEFAULT_APPLICATION: i32 = 7;

    extern "C" {
        static mach_task_self_: u32;
        fn task_policy_set(task: u32, flavor: u32, info: *const i32, count: u32) -> i32;
        fn pthread_self() -> *mut c_void;
        fn pthread_set_qos_class_self_np(class: u32, relative: i32) -> i32;
        fn pthread_override_qos_class_start_np(
            thread: *mut c_void,
            class: u32,
            relative: i32,
        ) -> *mut c_void;
        fn pthread_override_qos_class_end_np(o: *mut c_void) -> i32;
    }

    thread_local! {
        /// What this thread last said ([`set`]).
        static NOW: std::cell::Cell<Option<Work>> = const { std::cell::Cell::new(None) };
    }

    /// The process has an application's role: the classes mean something.
    static ON: AtomicBool = AtomicBool::new(false);

    /// The engine thread, the keystrokes that wait for it, and the override
    /// that raises it while any does.
    struct Engine {
        thread: *mut c_void,
        waiting: usize,
        raised: *mut c_void,
    }
    // SAFETY: a pthread handle and an override object, both usable from any
    // thread; the engine thread lives as long as the process.
    unsafe impl Send for Engine {}
    static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);

    pub fn start() {
        if std::env::var(APP_ENV).as_deref() != Ok("1")
            || std::env::var("FLASHTEX_HOST_QOS").as_deref() == Ok("default")
        {
            return;
        }
        let role = [TASK_DEFAULT_APPLICATION];
        // SAFETY: this process's own port, and one `task_category_policy`.
        let r = unsafe { task_policy_set(mach_task_self_, TASK_CATEGORY_POLICY, role.as_ptr(), 1) };
        if r != 0 {
            eprintln!(
                "flashtex-host: no application role (task_policy_set: {r}); keystrokes run at the default priority"
            );
            return;
        }
        ON.store(true, Relaxed);
    }

    pub fn on() -> bool {
        ON.load(Relaxed)
    }

    pub fn set(work: Work) {
        if !on() || NOW.replace(Some(work)) == Some(work) {
            return;
        }
        let class = match work {
            Work::Key => USER_INTERACTIVE,
            Work::Rest => DEFAULT,
            Work::Fill => UTILITY,
        };
        // SAFETY: the calling thread's own class.
        unsafe { pthread_set_qos_class_self_np(class, 0) };
    }

    pub fn fill_command(c: &mut std::process::Command) {
        if on() {
            c.env(CHILD_ENV, "1");
        }
    }

    pub fn start_child() {
        if std::env::var_os(CHILD_ENV).is_some() {
            // SAFETY: the calling thread's own class (a lower one needs no
            // role).
            unsafe { pthread_set_qos_class_self_np(UTILITY, 0) };
        }
    }

    pub fn engine_thread() {
        if !on() {
            return;
        }
        set(Work::Key);
        *ENGINE.lock().unwrap_or_else(|p| p.into_inner()) = Some(Engine {
            // SAFETY: no arguments, always valid.
            thread: unsafe { pthread_self() },
            waiting: 0,
            raised: std::ptr::null_mut(),
        });
    }

    pub fn key_waits() {
        if !on() {
            return;
        }
        if let Some(e) = ENGINE.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
            e.waiting += 1;
            if e.raised.is_null() {
                // SAFETY: the engine thread has not ended (`Engine`).
                e.raised =
                    unsafe { pthread_override_qos_class_start_np(e.thread, USER_INTERACTIVE, 0) };
            }
        }
    }

    pub fn key_begun() {
        if !on() {
            return;
        }
        // (its own class first: it does not drop between the two)
        set(Work::Key);
        if let Some(e) = ENGINE.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
            e.waiting = e.waiting.saturating_sub(1);
            if e.waiting == 0 && !e.raised.is_null() {
                // SAFETY: started above, ended once.
                unsafe { pthread_override_qos_class_end_np(e.raised) };
                e.raised = std::ptr::null_mut();
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::Work;
    pub fn start() {}
    pub fn on() -> bool {
        false
    }
    pub fn set(_: Work) {}
    pub fn fill_command(_: &mut std::process::Command) {}
    pub fn start_child() {}
    pub fn engine_thread() {}
    pub fn key_waits() {}
    pub fn key_begun() {}
}

/// At the host's start, before its threads: take the application's role if
/// the app started it. Said once if the system refuses it, and all goes on
/// at the default priority.
pub fn start() {
    imp::start()
}

/// Whether this process has that role, so that the rest applies.
pub fn on() -> bool {
    imp::on()
}

/// What the calling thread does from here on. A new thread starts at the
/// default class, whatever its parent's: it has to say.
pub fn set(work: Work) {
    imp::set(work)
}

/// An engine this host runs as a child does [`Work::Fill`] (a child starts
/// at the default class too, and says so itself: [`start_child`]).
pub fn fill_command(c: &mut std::process::Command) {
    imp::fill_command(c)
}

/// In such a child, on the thread that runs the engine.
pub fn start_child() {
    imp::start_child()
}

/// The calling thread is the one that runs the compiles.
pub fn engine_thread() {
    imp::engine_thread()
}

/// A keystroke has come and waits for the engine thread.
pub fn key_waits() {
    imp::key_waits()
}

/// The engine thread begins a keystroke that waited ([`key_waits`]).
pub fn key_begun() {
    imp::key_begun()
}
