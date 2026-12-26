//! Builds TeX Live 2026's FreeType 2.14.1 (third_party/freetype), HarfBuzz
//! 12.3.2 (third_party/harfbuzz) and Graphite2 1.3.14 (third_party/graphite2),
//! all unmodified, with the configuration TeX Live's build uses
//! (libs/freetype2/Makefile.am, libs/harfbuzz/Makefile.am,
//! libs/graphite2/Makefile.am and their configure.ac at texlive-2026.1). Every
//! define and flag is listed, with its source, in the READMEs; the summary is:
//!
//! * FreeType: TeX Live runs FreeType's own `builds/unix` configure with
//!   `--disable-shared --without-bzip2 --without-brotli --without-harfbuzz
//!   --without-png --without-zlib`. That configure leaves `ftoption.h`
//!   unchanged, writes `ftconfig.h` from `builds/unix/ftconfig.h.in` (defining
//!   `HAVE_UNISTD_H` and `HAVE_FCNTL_H`) and `ftmodule.h` from `modules.cfg`,
//!   and compiles the 43 files of [`freetype::SOURCES`] with `-DFT2_BUILD_LIBRARY
//!   -DFT_CONFIG_CONFIG_H=<ftconfig.h> -DFT_CONFIG_MODULES_H=<ftmodule.h>
//!   -DFT_CONFIG_OPTIONS_H=<ftoption.h>` (plus `-DDARWIN_NO_CARBON` on macOS),
//!   `-std=c99 -O2 -fvisibility=hidden`.
//! * HarfBuzz: TeX Live compiles `src/harfbuzz.cc` (the amalgamation) and the
//!   subsetter sources with `-DHAVE_CONFIG_H -DHB_NO_MT -DHAVE_FALLBACK=1`
//!   and Graphite2's `-I<include> -DGRAPHITE2_STATIC` (`HAVE_GRAPHITE2` is
//!   in its `config.h`; here without `HB_NO_MT`: see `harfbuzz::build`),
//!   `-O2 -fno-rtti -fno-exceptions -fvisibility=hidden
//!   -fvisibility-inlines-hidden`, against configure's `config.h`
//!   (config/harfbuzz/config.h here) and `hb-version.h` (generated below from
//!   `src/hb-version.h.in`, as `config.status` does). The subsetter is
//!   vendored but not compiled: XeTeX never calls it.
//!
//! * Graphite2: TeX Live compiles the 28 files of [`graphite2::SOURCES`] with
//!   `-DGRAPHITE2_STATIC -DGRAPHITE2_NSEGCACHE -DGRAPHITE2_NTRACING`, the
//!   direct-threaded virtual machine (`direct_machine.cpp`, configure's
//!   `DIRECT_TYPE` for GCC and clang) and `FileFace.cpp` (`WITH_FILEFACE`),
//!   at `-O2`; HarfBuzz's `hb-graphite2.cc` calls it.
//!
//! All are compiled at `-O2` whatever the cargo profile, as TeX Live does.

use std::path::{Path, PathBuf};

/// HarfBuzz's version, from TeX Live's own `libs/harfbuzz/version.ac`
/// (vendored as third_party/harfbuzz/version.ac and sha-pinned with the
/// sources), as TeX Live's configure takes it.
fn hb_version(third_party: &Path) -> (String, String, String) {
    let ac = third_party.join("harfbuzz/version.ac");
    println!("cargo:rerun-if-changed={}", ac.display());
    let text = std::fs::read_to_string(&ac).unwrap();
    let v = text
        .lines()
        .find_map(|l| l.strip_prefix("m4_define([harfbuzz_version], ["))
        .and_then(|r| r.strip_suffix("])"))
        .expect("version.ac defines harfbuzz_version");
    let mut it = v.split('.').map(str::to_string);
    let (a, b, c) = (it.next(), it.next(), it.next());
    (a.unwrap(), b.unwrap(), c.unwrap())
}

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let third_party = manifest.join("../../../third_party");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=config");
    println!("cargo:rerun-if-changed=csrc");

    let ft_src = third_party.join("freetype/freetype-src");
    let hb_src = third_party.join("harfbuzz/harfbuzz-src");
    let gr_src = third_party.join("graphite2/graphite2-src");
    let ft_conf = out.join("freetype-config");
    let hb_conf = out.join("harfbuzz-config");
    freetype::configure(&ft_src, &ft_conf);
    harfbuzz::configure(&manifest, &hb_src, &hb_conf);

    // HarfBuzz's one large translation unit dominates; FreeType's 43 files
    // compile meanwhile.
    let hb = {
        let (hb_src, hb_conf, gr_src) = (hb_src.clone(), hb_conf.clone(), gr_src.clone());
        std::thread::spawn(move || harfbuzz::build(&hb_src, &hb_conf, &gr_src))
    };
    let gr = std::thread::spawn(move || graphite2::build(&gr_src));
    freetype::build(&ft_src, &ft_conf);
    let hb = hb.join().expect("HarfBuzz build thread panicked");
    // After HarfBuzz, which calls it: a static library comes after its
    // users on the link line (GNU ld reads each once, in order).
    gr.join().expect("Graphite2 build thread panicked");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=flashtex_graphite2");
    if let Some(dir) = rpath_cxx_runtime(&hb) {
        // For this crate's own targets, and (through `links` metadata,
        // DEP_FLASHTEX_XETEX_FONTLIBS_CXX_RPATH) for flashtex-xetex's, since
        // a `rustc-link-arg` never reaches a dependent's link.
        println!("cargo:rustc-link-arg=-Wl,-rpath,{}", dir.display());
        println!("cargo:cxx_rpath={}", dir.display());
    }

    // The layout probe (csrc/layout_probe.c): sizeof/offsetof of every
    // struct the FFI declares, read by the layout test.
    let mut probe = cc::Build::new();
    freetype::defines(&mut probe, &ft_src, &ft_conf);
    probe
        .include(hb_src.join("src"))
        .include(&hb_conf)
        .file(manifest.join("csrc/layout_probe.c"))
        .opt_level(2)
        .debug(false)
        .warnings(false);
    probe.compile("flashtex_fontlibs_probe");
}

/// Where the dynamic loader finds the C++ runtime that HarfBuzz needs.
///
/// A copy of `rpath_cxx_runtime` in crates/flashtex-engine/build.rs (#1232,
/// for xpdf); keep the two in step. The `cc` crate links `-lstdc++` on
/// Linux, and the linker finds it in the compiler's own library directory.
/// On an FHS system that directory is also on the loader's search path; on
/// NixOS (and any toolchain outside /usr) it is not, so flashtex-xetex and
/// its tests died with "libstdc++.so.6: cannot open shared object file".
/// When the compiler's libstdc++ lives outside /usr and /lib, this returns
/// its directory, to be recorded as an rpath. On macOS (libc++ from the SDK),
/// Windows and FHS Linux it returns `None`, so release binaries built there
/// are unchanged.
fn rpath_cxx_runtime(b: &cc::Build) -> Option<PathBuf> {
    if !is_target("CARGO_CFG_TARGET_OS", "linux") {
        return None;
    }
    let compiler = b.get_compiler();
    let out = std::process::Command::new(compiler.path())
        .args(compiler.args())
        .arg("-print-file-name=libstdc++.so")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    cxx_runtime_dir(String::from_utf8_lossy(&out.stdout).trim())
}

/// The directory to rpath, given the compiler's answer to
/// `-print-file-name=libstdc++.so`; `None` when there is nothing to add.
fn cxx_runtime_dir(printed: &str) -> Option<PathBuf> {
    let lib = Path::new(printed);
    // A bare name back means the compiler does not know the file.
    if !lib.is_absolute() {
        return None;
    }
    if ["/usr/", "/lib/", "/lib64/"]
        .iter()
        .any(|p| printed.starts_with(p))
    {
        return None;
    }
    lib.parent().map(Path::to_path_buf)
}

fn is_target(var: &str, value: &str) -> bool {
    std::env::var(var).as_deref() == Ok(value)
}

mod freetype {
    use super::*;

    /// What `make -n` in TeX Live's FreeType build compiles into
    /// `libfreetype.a` (`builds/unix` with the default `modules.cfg`), in its
    /// order. On Windows, where `builds/unix/ftsystem.c` (mmap) does not
    /// apply, `src/base/ftsystem.c` (ANSI stdio) replaces it.
    pub const SOURCES: &[&str] = &[
        "builds/unix/ftsystem.c",
        "src/base/ftdebug.c",
        "src/base/ftinit.c",
        "src/base/ftbase.c",
        "src/base/ftbbox.c",
        "src/base/ftbdf.c",
        "src/base/ftbitmap.c",
        "src/base/ftcid.c",
        "src/base/ftfstype.c",
        "src/base/ftgasp.c",
        "src/base/ftglyph.c",
        "src/base/ftgxval.c",
        "src/base/ftmm.c",
        "src/base/ftotval.c",
        "src/base/ftpatent.c",
        "src/base/ftpfr.c",
        "src/base/ftstroke.c",
        "src/base/ftsynth.c",
        "src/base/fttype1.c",
        "src/base/ftwinfnt.c",
        "src/truetype/truetype.c",
        "src/type1/type1.c",
        "src/cff/cff.c",
        "src/cid/type1cid.c",
        "src/pfr/pfr.c",
        "src/type42/type42.c",
        "src/winfonts/winfnt.c",
        "src/pcf/pcf.c",
        "src/bdf/bdf.c",
        "src/sfnt/sfnt.c",
        "src/autofit/autofit.c",
        "src/pshinter/pshinter.c",
        "src/smooth/smooth.c",
        "src/raster/raster.c",
        "src/svg/svg.c",
        "src/sdf/sdf.c",
        "src/cache/ftcache.c",
        "src/gzip/ftgzip.c",
        "src/lzw/ftlzw.c",
        "src/bzip2/ftbzip2.c",
        "src/psaux/psaux.c",
        "src/psnames/psnames.c",
        "src/dlg/dlgwrap.c",
    ];

    /// `ftmodule.h` as `builds/unix` generates it from the default
    /// `modules.cfg` (its order, which is the order FT_Init_FreeType adds
    /// the modules in).
    const FTMODULE_H: &str = "/* This is a generated file. */
FT_USE_MODULE( FT_Driver_ClassRec, tt_driver_class )
FT_USE_MODULE( FT_Driver_ClassRec, t1_driver_class )
FT_USE_MODULE( FT_Driver_ClassRec, cff_driver_class )
FT_USE_MODULE( FT_Driver_ClassRec, t1cid_driver_class )
FT_USE_MODULE( FT_Driver_ClassRec, pfr_driver_class )
FT_USE_MODULE( FT_Driver_ClassRec, t42_driver_class )
FT_USE_MODULE( FT_Driver_ClassRec, winfnt_driver_class )
FT_USE_MODULE( FT_Driver_ClassRec, pcf_driver_class )
FT_USE_MODULE( FT_Driver_ClassRec, bdf_driver_class )
FT_USE_MODULE( FT_Module_Class, sfnt_module_class )
FT_USE_MODULE( FT_Module_Class, autofit_module_class )
FT_USE_MODULE( FT_Module_Class, pshinter_module_class )
FT_USE_MODULE( FT_Renderer_Class, ft_smooth_renderer_class )
FT_USE_MODULE( FT_Renderer_Class, ft_raster1_renderer_class )
FT_USE_MODULE( FT_Renderer_Class, ft_svg_renderer_class )
FT_USE_MODULE( FT_Renderer_Class, ft_sdf_renderer_class )
FT_USE_MODULE( FT_Renderer_Class, ft_bitmap_sdf_renderer_class )
FT_USE_MODULE( FT_Module_Class, psaux_module_class )
FT_USE_MODULE( FT_Module_Class, psnames_module_class )
/* EOF */
";

    /// Writes `ftconfig.h` and `ftmodule.h` into `conf`, as FreeType's
    /// `builds/unix/configure` does into its build directory. Its
    /// `ftoption.h` is the unchanged `include/freetype/config/ftoption.h`
    /// (configure only edits it for the external libraries TeX Live turns
    /// off), so that file is used in place.
    pub fn configure(src: &Path, conf: &Path) {
        std::fs::create_dir_all(conf).unwrap();
        let input = std::fs::read_to_string(src.join("builds/unix/ftconfig.h.in")).unwrap();
        let mut ftconfig =
            String::from("/* ftconfig.h.  Generated from ftconfig.h.in by configure.  */\n");
        let unix = std::env::var("CARGO_CFG_UNIX").is_ok();
        let mut replaced = 0;
        for line in input.lines() {
            match line {
                "#undef HAVE_UNISTD_H" if unix => {
                    ftconfig.push_str("#define HAVE_UNISTD_H 1\n");
                    replaced += 1;
                }
                "#undef HAVE_FCNTL_H" if unix => {
                    ftconfig.push_str("#define HAVE_FCNTL_H 1\n");
                    replaced += 1;
                }
                _ => {
                    ftconfig.push_str(line);
                    ftconfig.push('\n');
                }
            }
        }
        assert!(
            !unix || replaced == 2,
            "builds/unix/ftconfig.h.in changed shape"
        );
        write_if_changed(&conf.join("ftconfig.h"), &ftconfig);
        write_if_changed(&conf.join("ftmodule.h"), FTMODULE_H);
    }

    /// The preprocessor flags of TeX Live's FreeType build, shared by the
    /// library and by the layout probe (which must see the same headers).
    pub fn defines(b: &mut cc::Build, src: &Path, conf: &Path) {
        b.include(conf)
            .include(src.join("builds/unix"))
            .include(src.join("include"))
            .define("FT_CONFIG_CONFIG_H", "<ftconfig.h>")
            .define("FT_CONFIG_MODULES_H", "<ftmodule.h>")
            .define("FT_CONFIG_OPTIONS_H", "<freetype/config/ftoption.h>");
        if is_target("CARGO_CFG_TARGET_OS", "macos") || is_target("CARGO_CFG_TARGET_OS", "ios") {
            b.define("DARWIN_NO_CARBON", None);
        }
    }

    pub fn build(src: &Path, conf: &Path) {
        println!("cargo:rerun-if-changed={}", src.display());
        let mut b = cc::Build::new();
        defines(&mut b, src, conf);
        b.define("FT2_BUILD_LIBRARY", None)
            .flag_if_supported("-std=c99")
            .flag_if_supported("-fvisibility=hidden")
            .opt_level(2)
            .debug(false)
            .warnings(false)
            .flag_if_supported("-w");
        let windows = is_target("CARGO_CFG_TARGET_OS", "windows");
        for s in SOURCES {
            let s = if windows && *s == "builds/unix/ftsystem.c" {
                "src/base/ftsystem.c"
            } else {
                s
            };
            b.file(src.join(s));
        }
        b.compile("flashtex_freetype");
    }
}

mod harfbuzz {
    use super::*;

    /// `libharfbuzz_a_SOURCES` of libs/harfbuzz/Makefile.am that XeTeX
    /// uses: the amalgamation, which includes every `hb-*.cc` of the shaper,
    /// the OpenType layout, math and font functions. The other 17 sources of
    /// that list are the subsetter (`hb-subset*.cc`, `graph/`), vendored and
    /// not compiled.
    const SOURCES: &[&str] = &["src/harfbuzz.cc"];

    /// `config.h` (config/harfbuzz/config.h) and `hb-version.h`, generated
    /// from `src/hb-version.h.in` exactly as TeX Live's `config.status` does
    /// (`@HB_VERSION_MAJOR@` etc. from libs/harfbuzz/version.ac).
    pub fn configure(manifest: &Path, src: &Path, conf: &Path) {
        std::fs::create_dir_all(conf).unwrap();
        let config = std::fs::read_to_string(manifest.join("config/harfbuzz/config.h")).unwrap();
        write_if_changed(&conf.join("config.h"), &config);
        let (major, minor, micro) = hb_version(&manifest.join("../../../third_party"));
        let template = std::fs::read_to_string(src.join("src/hb-version.h.in")).unwrap();
        let version = template
            .replace("@HB_VERSION_MAJOR@", &major)
            .replace("@HB_VERSION_MINOR@", &minor)
            .replace("@HB_VERSION_MICRO@", &micro)
            .replace("@HB_VERSION@", &format!("{major}.{minor}.{micro}"));
        assert!(
            !version.contains("@HB_"),
            "src/hb-version.h.in has an unknown substitution"
        );
        write_if_changed(&conf.join("hb-version.h"), &version);
    }

    /// Builds `libflashtex_harfbuzz.a` and returns its `cc::Build`, from
    /// which [`rpath_cxx_runtime`] asks the C++ compiler for its runtime.
    pub fn build(src: &Path, conf: &Path, graphite2: &Path) -> cc::Build {
        println!("cargo:rerun-if-changed={}", src.display());
        let mut b = cc::Build::new();
        // DEFS, DEFAULT_INCLUDES and AM_CPPFLAGS of libs/harfbuzz/Makefile:
        // -DHAVE_CONFIG_H -I<build dir> -DHB_NO_MT -DHAVE_FALLBACK=1
        // -I<harfbuzz-src/src>, except HB_NO_MT: an engine may move to
        // another thread (Globals is Send), so HarfBuzz keeps its locking and
        // atomic lazy globals. Locking changes no shaping result. The
        // compiler's default C++ dialect, as there (configure: "g++ supports
        // C++11 features by default... yes").
        b.cpp(true)
            .include(conf)
            .include(src.join("src"))
            // GRAPHITE2_INCLUDES (m4/kpse-graphite2-flags.m4).
            .include(graphite2.join("include"))
            .define("GRAPHITE2_STATIC", None)
            .define("HAVE_CONFIG_H", None)
            .define("HAVE_FALLBACK", "1")
            .flag_if_supported("-fno-rtti")
            .flag_if_supported("-fno-exceptions")
            .flag_if_supported("-fvisibility=hidden")
            .flag_if_supported("-fvisibility-inlines-hidden")
            .opt_level(2)
            .debug(false)
            .warnings(false)
            .flag_if_supported("-w");
        for s in SOURCES {
            b.file(src.join(s));
        }
        b.compile("flashtex_harfbuzz");
        b
    }
}

mod graphite2 {
    use super::*;

    /// `libgraphite2_a_SOURCES` of libs/graphite2/Makefile.am, in its order,
    /// with `direct_machine.cpp` (`DIRECT_TYPE`: configure's `GCC` is `yes`
    /// for GCC and clang) and `FileFace.cpp` (`WITH_FILEFACE`, always on);
    /// `json.cpp` is left out with tracing (`WITH_TRACING` is off). MSVC,
    /// where configure's `GCC` would be `no`, gets `call_machine.cpp`.
    const SOURCES: &[&str] = &[
        "src/CmapCache.cpp",
        "src/Code.cpp",
        "src/Collider.cpp",
        "src/Decompressor.cpp",
        "src/Face.cpp",
        "src/FeatureMap.cpp",
        "src/Font.cpp",
        "src/GlyphCache.cpp",
        "src/GlyphFace.cpp",
        "src/Intervals.cpp",
        "src/Justifier.cpp",
        "src/NameTable.cpp",
        "src/Pass.cpp",
        "src/Position.cpp",
        "src/Segment.cpp",
        "src/Silf.cpp",
        "src/Slot.cpp",
        "src/Sparse.cpp",
        "src/TtfUtil.cpp",
        "src/UtfCodec.cpp",
        "src/gr_char_info.cpp",
        "src/gr_face.cpp",
        "src/gr_features.cpp",
        "src/gr_font.cpp",
        "src/gr_logging.cpp",
        "src/gr_segment.cpp",
        "src/gr_slot.cpp",
        "src/FileFace.cpp",
    ];

    /// Builds `libflashtex_graphite2.a`. TeX Live's AM_CPPFLAGS are
    /// `-I<src> -I<include> -DGRAPHITE2_STATIC
    /// -DGRAPHITE2_CUSTOM_HEADER='<config.h>' -DGRAPHITE2_NSEGCACHE
    /// -DGRAPHITE2_NTRACING`; no source of 1.3.14 reads
    /// `GRAPHITE2_CUSTOM_HEADER`, so its `config.h` (header checks only) is
    /// not made. The compiler's default C++ dialect, as there (configure's
    /// `AX_CXX_COMPILE_STDCXX([11])` adds no flag when the default has
    /// C++11).
    pub fn build(src: &Path) {
        println!("cargo:rerun-if-changed={}", src.display());
        let mut b = cc::Build::new();
        b.cpp(true)
            .include(src.join("src"))
            .include(src.join("include"))
            .define("GRAPHITE2_STATIC", None)
            .define("GRAPHITE2_NSEGCACHE", None)
            .define("GRAPHITE2_NTRACING", None)
            .opt_level(2)
            .debug(false)
            .warnings(false)
            .flag_if_supported("-w")
            // The link line is printed by `main`, after HarfBuzz's.
            .cargo_metadata(false);
        for s in SOURCES {
            b.file(src.join(s));
        }
        let machine = if b.get_compiler().is_like_msvc() {
            "src/call_machine.cpp"
        } else {
            "src/direct_machine.cpp"
        };
        b.file(src.join(machine));
        b.compile("flashtex_graphite2");
    }
}

fn write_if_changed(path: &Path, contents: &str) {
    if std::fs::read_to_string(path).ok().as_deref() != Some(contents) {
        std::fs::write(path, contents).unwrap();
    }
}
