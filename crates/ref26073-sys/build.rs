//! Compiles the 3GPP TS 26.073 reference C code (AMR-NB fixed point, VAD option 1) from
//! `.cache/3gpp/ref26073/c-code` (run `just vectors`), the source list being its makefile's
//! (`SPC_OBJS` + `FIPOP_SRCS`, no `coder.c`/`decoder.c` mains). Then every global symbol the
//! library defines is renamed `ref_<name>` (`nm` + `objcopy --redefine-syms`), so it links next
//! to opencore, which defines the same names. 3GPP code is "all rights reserved": an oracle only.
use std::path::PathBuf;
use std::process::Command;

/// The gitignored `.cache/` of this checkout, or of the main checkout when building in a
/// `git worktree` (as `opencore-sys`).
fn cache_dir() -> PathBuf {
    let ws = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    if ws.join(".cache/3gpp/ref26073").exists() {
        return ws.join(".cache");
    }
    let out = Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .current_dir(&ws)
        .output()
        .ok()
        .filter(|o| o.status.success());
    match out {
        Some(o) => PathBuf::from(String::from_utf8_lossy(&o.stdout).trim())
            .parent()
            .map_or_else(|| ws.join(".cache"), |main| main.join(".cache")),
        None => ws.join(".cache"),
    }
}

/// `tool` of the C compiler's binutils: `$OBJCOPY`/`$NM` if set, else the compiler's cross
/// prefix (the host's `objcopy` leaves an aarch64 archive unchanged, without an error): the
/// name before `gcc`/`clang`/`cc`, a version suffix dropped (`CC=gcc-12` is plain `objcopy`,
/// `aarch64-linux-gnu-gcc-12` `aarch64-linux-gnu-objcopy`).
fn binutil(b: &cc::Build, tool: &str) -> String {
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

fn run(cmd: &mut Command) -> Vec<u8> {
    let out = cmd.output().unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
    assert!(
        out.status.success(),
        "{cmd:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

fn main() {
    let src = std::env::var_os("REF26073_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| cache_dir().join("3gpp/ref26073/c-code"));
    let makefile = std::fs::read_to_string(src.join("makefile")).unwrap_or_else(|e| {
        panic!(
            "3GPP TS 26.073 code not found at {}: run `just vectors` ({e})",
            src.display()
        )
    });
    // `SPC_OBJS= a.o b.o \` continued lines, then `FIPOP_SRCS=x.c y.c \` ...
    let list = |var: &str, ext: &str| -> Vec<String> {
        let start = makefile.find(&format!("{var}=")).expect(var) + var.len() + 1;
        let mut names = Vec::new();
        for line in makefile[start..].lines() {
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
    };
    let mut b = cc::Build::new();
    // typedefs.h only knows 32-bit `linux && i386` as little-endian PC: the same types here.
    // -fwrapv: basicop2.c detects overflow after a signed add (UB), as 1999 compilers wrapped.
    b // Legacy C: quiet, but what GCC >= 14 and Clang >= 16 reject fails here too (not `-w`,
        // which also hides -Werror; cc adds -Wall -Wextra before these flags).
        .flag("-Wno-all")
        .flag("-Wno-extra")
        .flag_if_supported("-Wno-builtin-declaration-mismatch")
        .flag("-Werror=implicit-function-declaration")
        .flag("-Werror=implicit-int")
        .flag("-Werror=int-conversion")
        .flag("-Werror=incompatible-pointer-types")
        .flag("-fwrapv")
        .opt_level(2)
        .include(&src)
        .define("linux", None)
        .define("i386", None)
        .define("WMOPS", "0")
        .define("VAD1", None);
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    for f in list("SPC_OBJS", ".o")
        .iter()
        .chain(&list("FIPOP_SRCS", ".c"))
    {
        let path = src.join(format!("{f}.c"));
        // `sp_enc.c` and `sp_dec.c` end in NUL padding: GCC warns about it on every build (in
        // every cargo run's output), so those compile from a copy without the NULs. Headers
        // still come from `src` (the include path).
        let code = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        if code.contains(&0) {
            let copy = out.join(format!("{f}.c"));
            std::fs::write(
                &copy,
                code.iter()
                    .filter(|&&c| c != 0)
                    .copied()
                    .collect::<Vec<_>>(),
            )
            .unwrap();
            b.file(copy);
        } else {
            b.file(path);
        }
    }
    b.compile("ref26073");

    let lib = out.join("libref26073.a");
    let nm = run(Command::new(binutil(&b, "nm"))
        .args(["--defined-only", "-g", "-P"])
        .arg(&lib));
    let mut map = String::new();
    let mut seen = std::collections::BTreeSet::new();
    for line in String::from_utf8_lossy(&nm).lines() {
        // archive member headers end in ':'; symbol lines are "name type value size"
        if let Some(name) = line.split_whitespace().next().filter(|n| !n.ends_with(':'))
            && seen.insert(name.to_string())
        {
            map += &format!("{name} ref_{name}\n");
        }
    }
    let syms = out.join("ref26073.syms");
    std::fs::write(&syms, map).unwrap();
    run(Command::new(binutil(&b, "objcopy"))
        .arg(format!("--redefine-syms={}", syms.display()))
        .arg(&lib));

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=REF26073_DIR");
}
