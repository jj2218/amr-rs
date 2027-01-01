#!/usr/bin/env bash
# `just lint`: clippy on every target and configuration (the oracles' tests included), the minimum
# Rust version, the builds without std and for WebAssembly, docs, the stage timers' benches and the fuzz targets. One
# job per target directory, in parallel; the `--lib` passes of `lint-lib` that another
# pass here covers are left out. Prints a failing job's log only.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib.sh
C=$(codecs | p_args) F=$(featured | p_args) N=$(no_std | p_args)
D="-D warnings"
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-$((($(nproc) + 3) / 4))}
logs=$(mktemp -d)
trap 'rm -rf "$logs"' EXIT
jobs=()
job() { local n=$1; shift; ("$@") >"$logs/$n" 2>&1 & jobs+=("$! $n"); }
main() {
    RUSTFLAGS="--cfg oracle" cargo clippy -q --workspace --all-targets --locked -- $D \
        && cargo clippy -q $C --lib --locked --target aarch64-unknown-linux-gnu --target host-tuple -- $D \
        && RUSTDOCFLAGS="$D" cargo doc -q $C --no-deps --locked
}
job main main
job msrv just msrv
job portable env RUSTFLAGS="--cfg oracle --cfg portable" CARGO_TARGET_DIR=target/portable cargo clippy -q $C --all-targets --locked -- $D
job no_intrinsics env RUSTFLAGS="--cfg portable --cfg no_intrinsics" CARGO_TARGET_DIR=target/noint cargo clippy -q $C --lib --locked -- $D
job stages env RUSTFLAGS="--cfg codec_stages --cap-lints allow" CARGO_TARGET_DIR=target/stages cargo check -q $C --bench codec --locked
[ -z "$F" ] || job no-features env RUSTFLAGS="--cfg oracle" CARGO_TARGET_DIR=target/nofeat cargo clippy -q $F --no-default-features --all-targets --locked -- $D
job wasm env RUSTFLAGS="$D" CARGO_TARGET_DIR=target/wasm cargo build -q $C --lib --locked --target wasm32-unknown-unknown
[ -z "$N" ] || job no_std env RUSTFLAGS="$D" CARGO_TARGET_DIR=target/nostd cargo build -q $N --lib --no-default-features --locked --target thumbv7em-none-eabihf --target x86_64-unknown-none
for m in fuzz/*/Cargo.toml; do
    f=${m%/Cargo.toml}
    job "fuzz-${f#fuzz/}" cargo clippy -q --manifest-path "$m" --locked -- $D
done
rc=0
for j in "${jobs[@]}"; do
    wait "${j%% *}" || { echo "lint: ${j#* } FAILED"; tail -60 "$logs/${j#* }"; rc=1; }
done
[ $rc -ne 0 ] || echo "lint: ok (${#jobs[@]} jobs)"
exit $rc
