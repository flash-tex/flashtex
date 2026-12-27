//! `flashtex-host`: the engine host (DESIGN.md §3, §5). One program:
//!
//! * `flashtex-host --socket PATH ...` serves `display-list-v3` over a Unix
//!   socket (docs/protocol/display-list-v3.md §6) from a resident,
//!   incremental engine: [`flashtex_engine::host::server`].
//! * `flashtex-host serve|iserve|bench|open|selftest|layout ...` are the
//!   resident engine's line protocols and measurements:
//!   [`flashtex_engine::host::tools`].
//! * Invoked as `pdftex` (argv[0]), it is the engine itself, as
//!   `flashtex-initex` is: the format cache builds formats by running the
//!   current program as `pdftex -ini ...`, and an export (`"export": true`)
//!   runs it as a child with pdflatex's command line.
//!
//! GPL-2.0-or-later like the engine. The app never links this program; it
//! runs it and talks to its socket.

/// Linux and macOS: undo logs in mappings of their own, everything else
/// jemalloc's (Linux) or libmalloc's (macOS) (`flashtex_engine::logalloc`;
/// lane P4-MEMORY-BUDGET). A `mem-stats` build's counting allocator does
/// the same underneath.
#[cfg(all(
    any(target_os = "linux", target_os = "macos"),
    not(feature = "mem-stats")
))]
#[global_allocator]
static ALLOC: flashtex_engine::logalloc::HostAlloc = flashtex_engine::logalloc::HostAlloc;

fn main() {
    let mut argv: Vec<String> = std::env::args_os()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    // `argv[0]`'s file name, or on Windows (which cannot set `argv[0]`)
    // what `flashtex_engine::os::engine_command` put in the environment.
    let invoked_as = flashtex_engine::os::invoked_as(argv.first().map_or("", String::as_str));
    if invoked_as == "pdftex" {
        if let Some(a0) = argv.first_mut() {
            if cfg!(windows) {
                // As on Unix, where the engine sees `argv[0]` = `pdftex`.
                *a0 = invoked_as;
            }
        }
        engine(&argv);
    }
    // Low Memory: the allocator that returns freed pages (macOS; re-runs
    // this program once, before any thread starts).
    #[cfg(target_os = "macos")]
    flashtex_engine::profile::space_efficient_startup();
    flashtex_engine::host::crash::install();
    // The host's output directory is its own: `\include{chapters/one}`
    // makes `chapters/` there, as pdflatex in the project directory finds
    // it (`system::make_output_subdir`, #1654). The engine above only with
    // `FLASHTEX_OUTPUT_SUBDIRS=1` (the host's export runs).
    flashtex_engine::system::set_output_subdirs(true);
    // BOX-MEMO is on in the host that serves edits (the socket, `serve`,
    // `iserve`), unless `FLASHTEX_BOXMEMO=off`: it records in an edit's
    // window and replays (docs/design/engine-v2/BOX-MEMO.md §11). The
    // command-line engine above and the host's other tools (`selftest`,
    // which compares resumed runs word for word, `bench`, `open`, `layout`)
    // keep it off.
    if !matches!(
        argv.get(1).map(String::as_str),
        Some("selftest" | "bench" | "open" | "layout")
    ) {
        flashtex_engine::boxmemo::set_default_on();
        // (the per-compile checks' files outside the document vouched for
        // by the kernel's events, `fswatch`; `FLASHTEX_FSWATCH=off`)
        flashtex_engine::fswatch::enable();
        #[cfg(unix)]
        flashtex_engine::latexminted::enable();
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    flashtex_engine::logalloc::set_enabled(std::env::var_os("FLASHTEX_NO_LOG_MAPS").is_none());
    // (the host's large blocks in mappings of their own, macOS; not under Low
    // Memory, whose allocator returns freed pages itself: `logalloc`)
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    flashtex_engine::logalloc::set_large_blocks(
        !flashtex_engine::profile::allocator_returns_free_pages(),
    );
    // (macOS: the large blocks' spares, in MB, for A/B; `logalloc`)
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    if let Some(mb) = std::env::var("FLASHTEX_SPARE_MB")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
    {
        flashtex_engine::logalloc::set_spare_cap(mb << 20);
    }
    let code = match argv.get(1).map(String::as_str) {
        Some("serve" | "iserve" | "bench" | "open" | "selftest" | "layout") => {
            flashtex_engine::host::tools::main(argv)
        }
        _ => flashtex_engine::host::server::main(argv),
    };
    std::process::exit(code)
}

/// The engine's driver, as `flashtex-initex`'s (src/main.rs).
fn engine(argv: &[String]) -> ! {
    use flashtex_engine::system;
    flashtex_engine::sched::start_child();
    let o = flashtex_engine::cli::parse(argv);
    system::configure(o);
    // (one run: the lookup memo would serve no later compile)
    system::lookup_memo_off();
    flashtex_engine::host::pin_clock_from_env();
    if std::env::var_os("FLASHTEX_PREVIEW").is_some_and(|v| v == "1") {
        flashtex_engine::pdftex::set_preview(true);
    }
    flashtex_engine::displaylist::init_from_env();
    if std::env::var_os("FLASHTEX_DIAGNOSTICS").is_some_and(|v| v == "1") {
        flashtex_engine::diag::set_enabled(true);
    }
    flashtex_engine::host::passreport::start_from_env();
    let mut g = flashtex_engine::Globals::new();
    g.tex_body();
    flashtex_engine::displaylist::finish();
    system::final_end(&mut g)
}
