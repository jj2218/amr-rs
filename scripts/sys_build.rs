// Shared by the C oracles' build scripts: every crates/*-sys/build.rs has
//     #[allow(dead_code)] // each build uses a part
//     mod sys_build { include!("../../scripts/sys_build.rs"); }
// An include, not a crate: nothing to publish or version.
//
// Strict float (`assert_strict`): a strict-IEEE oracle is only an oracle if nothing overrides
// its float flags. The cc crate puts the user's CFLAGS / CFLAGS_<target> / TARGET_CFLAGS (and a
// `CC="gcc <flags>"` wrapper's flags) after the build script's, so the last `-ffast-math` wins
// and the oracle silently changes (measured: `CFLAGS=-ffast-math` fails aotuv-sys's
// `spike_hashes`). `-mfma`/`-march=` stay allowed: with contraction pinned off
// (`-ffp-contract=off`, every other contraction mode rejected here), the C source never becomes
// an FMA, so the ISA flags only change speed; but they also select a C library's own SIMD code
// paths (liblc3's NEON kernels on aarch64): its build script checks that. The integer oracles'
// counterpart is `assert_wrapping`.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The gitignored `.cache/` of this checkout, or of the main checkout when building in a
/// `git worktree` (which has no `.cache/` of its own): the first holding `marker`. The crate
/// gets it as `env!("CACHE_DIR")` (its `CACHE_DIR`, for the tests' other downloads).
pub fn cache_dir(marker: &str) -> PathBuf {
    let ws = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let main = || {
        let o = Command::new("git")
            .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
            .current_dir(&ws)
            .output()
            .ok()
            .filter(|o| o.status.success())?;
        Some(PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()).parent()?.join(".cache"))
    };
    let dir = Some(ws.join(".cache"))
        .filter(|d| d.join(marker).exists())
        .or_else(main)
        .unwrap_or_else(|| ws.join(".cache"));
    println!("cargo:rustc-env=CACHE_DIR={}", dir.display());
    dir
}

/// `tool` of the C compiler's binutils: `$OBJCOPY`/`$NM` if set, else the compiler's cross
/// prefix (the host's `objcopy` leaves an aarch64 archive unchanged, without an error): the
/// name before `gcc`/`clang`/`cc`, a version suffix dropped (`CC=gcc-12` is plain `objcopy`,
/// `aarch64-linux-gnu-gcc-12` `aarch64-linux-gnu-objcopy`).
pub fn binutil(b: &cc::Build, tool: &str) -> String {
    let var = tool.to_uppercase();
    println!("cargo:rerun-if-env-changed={var}");
    if let Ok(t) = std::env::var(&var) {
        return t;
    }
    let cc = b.get_compiler();
    let name = cc
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let base = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    let base = base.strip_suffix('-').unwrap_or(base);
    ["gcc", "clang", "cc"]
        .iter()
        .find_map(|c| {
            base.strip_suffix(c)
                .filter(|p| p.is_empty() || p.ends_with('-'))
        })
        .map_or_else(|| tool.to_string(), |p| format!("{p}{tool}"))
}

/// Runs `cmd`, panicking with its stderr if it fails; its stdout.
pub fn run(cmd: &mut Command) -> Vec<u8> {
    let out = cmd.output().unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
    assert!(
        out.status.success(),
        "{cmd:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

/// Legacy C: quiet, but what GCC >= 14 and Clang >= 16 reject fails here too (not `-w`, which
/// also hides -Werror; cc adds -Wall -Wextra before these flags).
pub fn legacy_c(b: &mut cc::Build) -> &mut cc::Build {
    b.flag("-Wno-all")
        .flag("-Wno-extra")
        .flag_if_supported("-Wno-builtin-declaration-mismatch")
        .flag("-Werror=implicit-function-declaration")
        .flag("-Werror=implicit-int")
        .flag("-Werror=int-conversion")
        .flag("-Werror=incompatible-pointer-types")
}

/// `malloc` that zeroes: the 3GPP coders read state their init leaves unwritten (AMR-WB's VAD
/// `stat_count`), so their output would depend on what the heap block held before.
pub fn zeroed_malloc(b: &mut cc::Build, out: &Path) {
    let h = out.join("zeroed_malloc.h");
    let text = "#include <stdlib.h>\n#define malloc(n) calloc(1, (n))\n";
    std::fs::write(&h, text).unwrap();
    b.flag("-include").flag(h);
}

/// A copy of a 3GPP reference's sources in `out` whose overflow and carry flags (two globals of
/// `basicop2.c`) are per thread, so tests call it in parallel; `overflow_flag()` gives the
/// calling thread's. (NUL bytes at a file's end, which GCC warns about on every build, dropped.)
pub fn thread_local_flags(src: &Path, out: &Path) -> std::path::PathBuf {
    let dir = out.join("c-code");
    std::fs::create_dir_all(&dir).unwrap();
    for e in std::fs::read_dir(src).unwrap() {
        let path = e.unwrap().path();
        if !path.extension().is_some_and(|x| x == "c" || x == "h" || x == "tab") {
            continue;
        }
        let mut code = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        code.retain(|&c| c != 0);
        let name = path.file_name().unwrap();
        if name == "basicop2.c" || name == "basic_op.h" {
            let text = String::from_utf8(code).unwrap();
            assert_eq!(text.matches("Flag Overflow").count(), 1, "{}", path.display());
            code = text
                .replace("Flag Overflow", "__thread Flag Overflow")
                .replace("Flag Carry", "__thread Flag Carry")
                .into_bytes();
            if name == "basicop2.c" {
                code.extend(b"\nFlag *overflow_flag(void) { return &Overflow; }\n");
            }
        }
        std::fs::write(dir.join(name), code).unwrap();
    }
    dir
}

/// The words ending in `ext` of a makefile's `VAR = a.o b.o \` list, continued lines included.
pub fn makefile_list(makefile: &str, var: &str, ext: &str) -> Vec<String> {
    let mut lines = makefile.lines().skip_while(|l| {
        !l.strip_prefix(var)
            .is_some_and(|r| r.trim_start().starts_with('='))
    });
    let first = lines
        .next()
        .unwrap_or_else(|| panic!("makefile: no `{var} =`"));
    let mut names = Vec::new();
    for line in std::iter::once(&first[first.find('=').unwrap() + 1..]).chain(lines) {
        names.extend(
            line.split_whitespace()
                .filter_map(|w| w.strip_suffix(ext))
                .map(String::from),
        );
        if !line.trim_end().ends_with('\\') {
            break;
        }
    }
    names
}

/// Renames every global symbol the archive `lib` defines `<prefix><name>` (`nm` + `objcopy
/// --redefine-syms`), so it links next to a library defining the same names.
pub fn prefix_all_symbols(b: &cc::Build, lib: &Path, prefix: &str) {
    let nm = run(Command::new(binutil(b, "nm"))
        .args(["--defined-only", "-g", "-P"])
        .arg(lib));
    let mut map = String::new();
    let mut seen = std::collections::BTreeSet::new();
    for line in String::from_utf8_lossy(&nm).lines() {
        // archive member headers end in ':'; symbol lines are "name type value size"
        if let Some(name) = line.split_whitespace().next().filter(|n| !n.ends_with(':'))
            && seen.insert(name.to_string())
        {
            map += &format!("{name} {prefix}{name}\n");
        }
    }
    let syms = lib.with_extension("syms");
    std::fs::write(&syms, map).unwrap();
    run(Command::new(binutil(b, "objcopy"))
        .arg(format!("--redefine-syms={}", syms.display()))
        .arg(lib));
}

/// The compiler's final arguments (the user's CFLAGS and CC wrapper included).
fn final_args(b: &cc::Build) -> Vec<String> {
    b.get_compiler()
        .to_command()
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

/// Fails the build if `b`'s final compiler command could make signed overflow other than wrap:
/// the integer oracles' basic operators detect overflow after a signed add, as 1999-2001
/// compilers wrapped (`-fwrapv` pins it).
pub fn assert_wrapping(b: &cc::Build) {
    let bad: Vec<String> = final_args(b)
        .into_iter()
        .filter(|a| {
            a == "-fno-wrapv"
                || a == "-ftrapv"
                || a.starts_with("-fsanitize=")
                    && (a.contains("overflow") || a.contains("undefined"))
        })
        .collect();
    assert!(
        bad.is_empty(),
        "integer C oracle: {bad:?} would trap or change its signed overflow (they come from \
         CFLAGS, CFLAGS_<target>, TARGET_CFLAGS, the CC wrapper or RUSTFLAGS); unset them"
    );
}

/// Fails the build if `b`'s final compiler command could change float results, or if the
/// target's float math is not the verified SSE2/AArch64 kind (x87 elsewhere is not strict).
pub fn assert_strict(b: &cc::Build) {
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    assert!(
        arch == "x86_64" || arch == "aarch64",
        "strict-IEEE C oracle: target arch `{arch}` is unverified (x86_64 and aarch64 only: \
         elsewhere, e.g. x87 math, float results are not strict)"
    );
    let bad: Vec<String> = final_args(b)
        .into_iter()
        .filter(|a| changes_floats(a))
        .collect();
    assert!(
        bad.is_empty(),
        "strict-IEEE C oracle: {bad:?} would change its float results (they come from CFLAGS, \
         CFLAGS_<target>, TARGET_CFLAGS, the CC wrapper or RUSTFLAGS); unset them for this build"
    );
}

/// GCC/Clang flags that let the compiler reorder, contract, approximate or narrow float
/// arithmetic.
fn changes_floats(a: &str) -> bool {
    const EXACT: &[&str] = &[
        "-ffast-math",
        "-Ofast",
        "-funsafe-math-optimizations",
        "-fassociative-math",
        "-freciprocal-math",
        "-ffinite-math-only",
        "-fno-signed-zeros",
        "-fno-trapping-math",
        "-fcx-limited-range",
        "-fcx-fortran-rules",
        "-fsingle-precision-constant",
        "-fapprox-func",
        "-menable-unsafe-fp-math",
        "-mrecip",
        "-m32",
        "-m80387",
    ];
    EXACT.contains(&a)
        || a.starts_with("-mrecip=")
        || a.starts_with("-ffp-contract=") && a != "-ffp-contract=off"
        || a.starts_with("-ffp-model=") && a != "-ffp-model=strict"
        || a.starts_with("-mfpmath=") && a != "-mfpmath=sse"
}

/// A speed copy (a bench bar named for its flags: Debian's, `-march=x86-64-v3`) gets the user's
/// CFLAGS too, and with them is not the build it is named for (`CFLAGS=-mfma`: a contracted
/// "Debian" bar): says so, naming them.
fn warn_user_cflags(copy: &str) {
    let target = std::env::var("TARGET").unwrap_or_default();
    let keys = [
        "CFLAGS".to_string(),
        "TARGET_CFLAGS".to_string(),
        format!("CFLAGS_{target}"),
        format!("CFLAGS_{}", target.replace('-', "_")),
    ];
    for k in keys {
        match std::env::var(&k) {
            Ok(v) if !v.trim().is_empty() => println!(
                "cargo:warning=the {copy} speed copy is built with {k}={v}: \
                 its speed is not the named build's"
            ),
            _ => {}
        }
    }
}

/// A speed copy (benchmark-only): `b`'s objects linked (`<cc> -r <link_args>`) into one
/// relocatable object `<lib>.o` whose only globals are `syms`' new names, each `(old, new)`
/// renamed (one `objcopy` pass), archived as `lib<lib>.a`; then `cfg(<cfg>)` and
/// `env!("C_TOOLCHAIN")`. Without GCC and
/// binutils it is skipped with a warning naming `what`, and the oracle still builds.
pub fn speed_copy(
    b: &cc::Build,
    what: &str,
    lib: &str,
    cfg: &str,
    link_args: &[&str],
    syms: &[(String, String)],
) {
    println!("cargo::rustc-check-cfg=cfg({cfg})");
    println!("cargo:rerun-if-env-changed=OBJCOPY");
    warn_user_cflags(what);
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let cc = b.get_compiler();
    if !cc.is_like_gnu() || cc.is_like_clang() {
        println!("cargo:warning={what} copy skipped: its relocatable link needs GCC");
        return;
    }
    let objs = b.compile_intermediates();
    let merged = out.join(format!("{lib}.o"));
    let ok = |c: &mut Command| c.status().is_ok_and(|s| s.success());
    let mut link = Command::new(cc.path());
    link.arg("-r").args(link_args).arg("-o").arg(&merged).args(&objs);
    let mut oc = Command::new(binutil(b, "objcopy"));
    for (old, new) in syms {
        if old != new {
            oc.arg(format!("--redefine-sym={old}={new}"));
        }
        oc.arg(format!("--keep-global-symbol={new}"));
    }
    oc.arg(&merged);
    let archive = out.join(format!("lib{lib}.a"));
    let _ = std::fs::remove_file(&archive);
    let mut ar = b.get_archiver();
    ar.arg("crs").arg(&archive).arg(&merged);
    for (step, c) in [
        ("relocatable link", &mut link),
        ("objcopy", &mut oc),
        ("ar", &mut ar),
    ] {
        if !ok(c) {
            println!("cargo:warning={what} copy skipped: {step} failed");
            return;
        }
    }
    println!("cargo:rustc-link-lib=static={lib}");
    println!("cargo:rustc-cfg={cfg}");
    // A speed copy's output (-O3 float, no strictness) depends on the compiler and libm: a test
    // pins it on the toolchain it was measured with, `env!("C_TOOLCHAIN")` naming this one.
    let out = |c: &mut Command| {
        c.output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    };
    let version = out(Command::new(cc.path()).arg("-dumpfullversion"));
    let libc = out(Command::new("getconf").arg("GNU_LIBC_VERSION"));
    println!("cargo:rustc-env=C_TOOLCHAIN=gcc {version}, {libc}");
}
