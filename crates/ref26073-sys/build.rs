//! Compiles the 3GPP TS 26.073 reference C code (AMR-NB fixed point) from
//! `.cache/3gpp/ref26073/c-code` (run `just vectors`), the source list being its makefile's
//! (`SPC_OBJS` + `FIPOP_SRCS`, no `coder.c`/`decoder.c` mains). Then every global symbol the
//! library defines is renamed `ref_<name>` (`nm` + `objcopy --redefine-syms`), so it links next
//! to opencore, which defines the same names. Built twice: VAD option 1 as `ref_`, option 2 as
//! `ref2_`. 3GPP code is "all rights reserved": an oracle only.
use std::path::PathBuf;

#[allow(dead_code)] // each build uses a part
mod sys_build {
    include!("../../scripts/sys_build.rs");
}
use sys_build::*;

fn main() {
    let cache = cache_dir("3gpp/ref26073");
    let src = std::env::var_os("REF26073_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| cache.join("3gpp/ref26073/c-code"));
    let makefile = std::fs::read_to_string(src.join("makefile")).unwrap_or_else(|e| {
        panic!(
            "3GPP TS 26.073 code not found at {}: run `just vectors` ({e})",
            src.display()
        )
    });
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    // the makefile's `SPC_OBJS` + `FIPOP_SRCS`
    let files: Vec<PathBuf> = makefile_list(&makefile, "SPC_OBJS", ".o")
        .iter()
        .chain(&makefile_list(&makefile, "FIPOP_SRCS", ".c"))
        .map(|f| {
            let path = src.join(format!("{f}.c"));
            // `sp_enc.c` and `sp_dec.c` end in NUL padding: GCC warns about it on every build (in
            // every cargo run's output), so those compile from a copy without the NULs. Headers
            // still come from `src` (the include path).
            let mut code =
                std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            if !code.contains(&0) {
                return path;
            }
            code.retain(|&c| c != 0);
            let copy = out.join(format!("{f}.c"));
            std::fs::write(&copy, code).unwrap();
            copy
        })
        .collect();
    // the makefile's `VAD=` picks the encoder's detector at compile time: one library for each
    for (vad, lib, prefix) in [
        ("VAD1", "ref26073", "ref_"),
        ("VAD2", "ref26073v2", "ref2_"),
    ] {
        let mut b = cc::Build::new();
        // typedefs.h only knows 32-bit `linux && i386` as little-endian PC: the same types here.
        // -fwrapv: basicop2.c detects overflow after a signed add (UB), as 1999 compilers wrapped.
        legacy_c(&mut b)
            .flag("-fwrapv")
            .opt_level(2)
            .include(&src)
            .define("linux", None)
            .define("i386", None)
            .define("WMOPS", "0")
            .define(vad, None)
            .files(&files);
        zeroed_malloc(&mut b, &out);
        assert_wrapping(&b);
        b.compile(lib);
        prefix_all_symbols(&b, &out.join(format!("lib{lib}.a")), prefix);
    }
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=REF26073_DIR");
    // a scratch copy with debug prints (REF26073_DIR) rebuilds when edited
    println!("cargo:rerun-if-changed={}", src.display());
}
