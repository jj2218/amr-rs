#!/usr/bin/env bash
# `just test`: the codec tests in five configurations: runtime AVX2 dispatch (the whole
# workspace), the portable path (the runtime dispatch compiled out), SSE4.1 (the lib tests of
# crates with an SSE4.1 `cfg!` branch), no default features (crates with features), and no
# intrinsics (the baseline SSE2 kernels' portable bodies: AMR-NB's vectors, LC3's tests). Each
# configuration builds once (`--no-run`, the builds in parallel, separate target dirs); then
# every test binary of every configuration runs at once, from its package directory as cargo
# runs it, plus the doc tests. `cargo test` runs a
# configuration's binaries one after another (277 + 260 + 27 s serially; the longest single
# test, the reference encoder on the WB vectors, is serial by design). One line per binary run;
# a failing run's whole log. The C-oracle tests (C_ONLY) run once per change of their inputs.
# TARGET=aarch64 (`just test-aarch64`): one cross-built configuration (aarch64's own kernels,
# NEON where a simd.rs has them, else the portable code; optimised, overflow checks and debug assertions on), every binary under
# qemu-aarch64. Correctness only: qemu's timing means nothing. No doc tests, no C_ONLY tests.
# TARGET=nehalem (the test-nehalem recipe, AMR only): the AMR vectors on the dispatch build under qemu-x86_64
# without AVX2 (~8 min).
set -uo pipefail
cd "$(dirname "$0")/.."
logs=$(mktemp -d)
trap 'rm -rf "$logs"' EXIT
. scripts/lib.sh  # codecs, featured, C_ONLY

# aarch64: every codec crate present (a product export has a subset), and the -sys crates whose
# own tests pin the C oracle on that target
pkgs=$({ codecs; for c in crates/*-sys/tests/oracle.rs; do [ -e "$c" ] && basename "$(dirname "$(dirname "$c")")"; done; } | p_args)
# --cfg portable only changes crates with a runtime dispatch: the rest would run twice
simd=$(for c in $(grep -ls is_x86_feature_detected crates/*/src/simd.rs); do c=${c#crates/}; printf -- '-p %s ' "${c%%/*}"; done)
# --cfg oracle: the C-oracle unit tests in src/ (out of a published `.crate`: package-test.sh)
configs=("dispatch|--cfg oracle|target|--workspace")
[ -z "$simd" ] || configs+=("portable|--cfg oracle --cfg portable|target/portable|$simd")
# a `cfg!(target_feature = "sse4.1")` branch is otherwise compiled out on x86-64: its lib tests
sse41=$(grep -rl 'target_feature = "sse4' crates/*/src 2>/dev/null | cut -d/ -f2 | sort -u | sed 's/^/-p /')
grep -qw sse4_1 /proc/cpuinfo 2>/dev/null || { [ -z "$sse41" ] || echo "test: no SSE4.1 here: its configuration skipped"; sse41=""; }  # SIGILL
[ -z "$sse41" ] || configs+=("sse41|--cfg oracle -C target-feature=+sse4.1|target/sse41|--lib $(echo $sse41)")
# no AVX2 here (x86-64): the dispatch configuration runs the portable paths a second time
[ "${TARGET:-}" = aarch64 ] || [ "$(uname -m)" != x86_64 ] || grep -qw avx2 /proc/cpuinfo 2>/dev/null \
    || echo "test: no AVX2 here: the dispatch configuration runs the portable paths (AVX2 copies untested)"
# no cargo features. sample-rate: no sinc tables, the converters `new` refuses skipped; AMR-WB: no
# AVX2 detection, so what the shipped build runs on a CPU without it (AMR-NB's is `portable`'s
# code, instruction for instruction; LC3's own square root is tested in `noint-lc3`)
nofeat=$(featured | grep -vxE 'amr-nb|lc3' | p_args)
[ -z "$nofeat" ] || configs+=("nofeat|--cfg oracle|target/nofeat|--no-default-features $nofeat")
# --cfg no_intrinsics: AMR-NB's vectors (release), LC3's tests
noint="--cfg oracle --cfg portable --cfg no_intrinsics"
[ ! -d crates/amr-nb ] || configs+=("noint|$noint|target/noint|--release -p amr-nb --test conformance")
[ ! -d crates/lc3 ] || configs+=("noint-lc3|$noint|target/noint|--no-default-features -p lc3")
runner=()
if [ "${TARGET:-}" = aarch64 ]; then
    t=aarch64-unknown-linux-gnu
    rustup target list --installed | grep -qx $t || rustup target add $t
    export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc
    export CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc
    export CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
    export CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true
    configs=("aarch64|--cfg oracle|target/aarch64|--release --target $t $pkgs")
    runner=(qemu-aarch64 -L /usr/aarch64-linux-gnu)
elif [ "${TARGET:-}" = nehalem ]; then
    # the dispatch build on a CPU without AVX2 (qemu's Nehalem: SSE4.2): the runtime fallbacks,
    # as shipped (not `portable`'s build); the AMR vectors
    configs=()
    [ ! -d crates/amr-nb ] || configs+=("nehalem-nb|--cfg oracle|target/nehalem|--release -p amr-nb --test conformance")
    [ ! -d crates/amr-wb ] || configs+=("nehalem-wb|--cfg oracle|target/nehalem|--release -p amr-wb --test conformance --test enc_conformance")
    runner=(qemu-x86_64 -cpu Nehalem)
    [ ${#configs[@]} -gt 0 ] || { echo "test: nehalem: no AMR crate here"; exit 0; }
fi
# build: every config's test binaries as "<config> <package dir> <executable>" lines
build() {
    local name=$1 flags=$2 dir=$3 args=$4
    # shellcheck disable=SC2086 # args are words
    RUSTFLAGS="$flags" CARGO_TARGET_DIR="$dir" cargo test --locked --no-run \
        --message-format=json $args 2>"$logs/build-$name" | grep '"test":true' |
        sed -n 's/.*"manifest_path":"\([^"]*\)\/Cargo.toml".*"executable":"\([^"]*\)".*/\1 \2/p' |
        sed "s|^|$name |" >"$logs/list-$name"
    [ "${PIPESTATUS[0]}" -eq 0 ]
}
# Tests of the C oracles and the vectors alone (lib.sh's C_ONLY): their results can't depend on
# the Rust configuration, so only the dispatch run has them.
# Their result depends only on the inputs below (C sources and vectors are SHA-pinned by the
# fetch scripts; the C build: the compiler's version, the cc crate's version, every CC/CFLAGS
# environment variable): a passing dispatch run stamps the inputs' hash, and later runs skip
# them while it is unchanged (the TS 26.173 reference encoder alone is ~125 s of every check).
c_tests=$(grep -rlE "fn ($(IFS='|'; echo "${C_ONLY[*]}"))\(" crates/*/tests | cut -d/ -f1-3 | sort -u)  # their directories
c_key=$({
    find crates/*-sys $c_tests scripts/fetch.sh $(grep -lxE '(source|\.) scripts/fetch.sh' scripts/*.sh) scripts/sys_build.rs \
        -type f | sort -u | xargs sha256sum
    ${CC:-cc} --version 2>&1
    grep -A1 '^name = "cc"$' Cargo.lock
    env | grep -E '^(HOST_|TARGET_)?(CC|CFLAGS|CRATE_CC_NO_DEFAULTS)[_=]' | sort
} | sha256sum | cut -c1-32)
c_stamp=.cache/checked-c/$c_key
c_cached=false
[ -e "$c_stamp" ] && c_cached=true
skips() {
    [ "$1" = dispatch ] && ! $c_cached && return
    printf -- '--exact\n'
    local t
    for t in "${C_ONLY[@]}"; do
        # aarch64: the -sys crates' oracle pins run (the C on that target), the rest is skipped
        [ "$1" = aarch64 ] && [[ $t =~ ^(oracle|spike)_hashes$ ]] && continue
        printf -- '--skip\n%s\n' "$t"
    done
}
rc=0
pids=()
# Every target dir made first, one by one: cargo creates a missing one atomically (a temp dir
# beside it, renamed), and the parallel builds below raced on that under a fresh `target/`
# (vorbis-enc-rs CI, 2026-12-05: "No such file or directory ... target/sse41XXXXXX").
for c in "${configs[@]}"; do
    IFS='|' read -r _ _ dir _ <<<"$c"
    mkdir -p "$dir"
done
for c in "${configs[@]}"; do
    IFS='|' read -r name flags dir args <<<"$c"
    build "$name" "$flags" "$dir" "$args" &
    pids+=($!)
done
for i in "${!pids[@]}"; do
    if ! wait "${pids[$i]}"; then
        name=${configs[$i]%%|*}
        echo "test: $name build FAILED:"
        cat "$logs/build-$name"
        rc=1
    fi
done
[ $rc -eq 0 ] || exit 1

# run: one test binary (or the doc tests) into its log; a summary line, the log on failure
run() {
    local label=$1 log=$2 start=$SECONDS
    shift 2
    if "$@" >"$log" 2>&1; then
        echo "test: $label ok ($(grep -o '[0-9]* passed' "$log" | awk '{s += $1} END {print s+0}') passed, $((SECONDS - start))s)"
    else
        echo "test: $label FAILED ($((SECONDS - start))s):"
        cat "$log"
        return 1
    fi
}
pids=()
n=0
while read -r name pkg exe; do
    n=$((n + 1))
    label="$name $(basename "$pkg") $(basename "$exe" | sed 's/-[0-9a-f]*$//')"
    mapfile -t skip < <(skips "$name")
    (cd "$pkg" && run "$label" "$logs/run-$n" ${runner[@]+"${runner[@]}"} "$exe" -q ${skip[@]+"${skip[@]}"}) &
    pids+=($!)
done < <(cat "$logs"/list-*)
if [ ${#runner[@]} -gt 0 ]; then
    for p in "${pids[@]}"; do wait "$p" || rc=1; done
    exit $rc
fi
RUSTFLAGS="--cfg oracle" run "dispatch doc tests" "$logs/doc" cargo test --locked --workspace --doc -q &
pids+=($!)
for p in "${pids[@]}"; do wait "$p" || rc=1; done
if $c_cached; then
    echo "test: C-oracle harness tests skipped (their inputs passed before: $c_stamp)"
elif [ $rc -eq 0 ]; then
    mkdir -p .cache/checked-c && touch "$c_stamp"
fi
exit $rc
