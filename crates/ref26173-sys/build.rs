//! Compiles the 3GPP TS 26.173 reference C code (AMR-WB fixed point) from
//! `.cache/3gpp/ref26173/c-code` (run `just vectors`), the source list being its makefile's
//! (`DOBJ`, without the `decoder.c` main). Then every global symbol the library defines is
//! renamed `refwb_<name>` (`nm` + `objcopy --redefine-syms`), so it links next to opencore and
//! the TS 26.073 reference (`ref_`), which define some of the same names. 3GPP code is "all
//! rights reserved": an oracle only.
use std::path::PathBuf;

#[allow(dead_code)] // each build uses a part
mod sys_build {
    include!("../../scripts/sys_build.rs");
}
use sys_build::*;

fn main() {
    let cache = cache_dir("3gpp/ref26173");
    let src = std::env::var_os("REF26173_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| cache.join("3gpp/ref26173/c-code"));
    let makefile = std::fs::read_to_string(src.join("makefile.gcc")).unwrap_or_else(|e| {
        panic!(
            "3GPP TS 26.173 code not found at {}: run `just vectors` ({e})",
            src.display()
        )
    });
    // the makefile's `DOBJ` but the `decoder` main
    let objs: Vec<String> = makefile_list(&makefile, "DOBJ", ".o")
        .into_iter()
        .filter(|o| o != "decoder")
        .collect();
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let code = thread_local_flags(&src, &out);
    let mut b = cc::Build::new();
    // typedefs.h only knows 32-bit `linux && i386` as little-endian PC: the same types here.
    // -fwrapv: basicop2.c detects overflow after a signed add (UB), as 2001 compilers wrapped.
    legacy_c(&mut b)
        .flag("-fwrapv")
        .opt_level(2)
        .include(&code)
        .define("linux", None)
        .define("i386", None)
        .define("WMOPS", "0");
    for f in &objs {
        b.file(code.join(format!("{f}.c")));
    }
    zeroed_malloc(&mut b, &out);
    assert_wrapping(&b);
    b.compile("ref26173");
    prefix_all_symbols(&b, &out.join("libref26173.a"), "refwb_");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=REF26173_DIR");
    // a scratch copy with debug prints (REF26173_DIR) rebuilds when edited
    println!("cargo:rerun-if-changed={}", src.display());
}
