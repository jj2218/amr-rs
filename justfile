# Every recurring task is a recipe here, backed by a script when it has logic: `just --list`.
# The recipes below `rules` are the development repository's, unchanged.

default:
    @just --list

# The full gate: export guard, format, lint, tests against the oracles (downloaded into .cache/)
check: rules fmt-check lint test

# Export guard: no third-party source, vectors or stray files in the repo
rules:
    @bash scripts/export-guard.sh

# The published codec crates present in this checkout (scripts/lib.sh), as `-p` arguments:
# recipe bodies stay the same in every product (a product's justfile copies them; doctor
# compares them). FEATURED: those with cargo features (a `--no-default-features` pass); NO_STD:
# those that build without std.
export CODECS := `bash -c '. scripts/lib.sh && codecs | p_args'`
export FEATURED := `bash -c '. scripts/lib.sh && featured | p_args'`
export NO_STD := `bash -c '. scripts/lib.sh && no_std | p_args'`

# Format check: the workspace and each fuzz workspace
fmt-check:
    cargo fmt --all --check
    for m in fuzz/*/Cargo.toml; do cargo fmt --manifest-path "$m" --check || exit 1; done

# Clippy on every target and configuration (the oracles' tests included), fuzz targets, docs; the stage timers' benches compile
lint: oracles msrv lint-lib
    RUSTFLAGS="--cfg oracle" cargo clippy --workspace --all-targets --locked -- -D warnings
    RUSTFLAGS="--cfg oracle --cfg portable" CARGO_TARGET_DIR=target/portable cargo clippy $CODECS --all-targets --locked -- -D warnings
    [ -z "$FEATURED" ] || RUSTFLAGS="--cfg oracle" CARGO_TARGET_DIR=target/nofeat cargo clippy $FEATURED --no-default-features --all-targets --locked -- -D warnings
    RUSTFLAGS="--cfg codec_stages --cap-lints allow" CARGO_TARGET_DIR=target/stages cargo check -q $CODECS --bench codec --locked
    for m in fuzz/*/Cargo.toml; do cargo clippy --manifest-path "$m" --locked -- -D warnings || exit 1; done

# The oracle-free half of lint (what product CI runs): the libraries' clippy with runtime
# dispatch, portable, without features and on aarch64; the `no_std` ones built for two targets
# without std; docs
lint-lib:
    cargo clippy -q $CODECS --lib --locked -- -D warnings
    RUSTFLAGS="--cfg portable" CARGO_TARGET_DIR=target/portable cargo clippy -q $CODECS --lib --locked -- -D warnings
    RUSTFLAGS="--cfg portable --cfg no_intrinsics" CARGO_TARGET_DIR=target/noint cargo clippy -q $CODECS --lib --locked -- -D warnings
    [ -z "$FEATURED" ] || CARGO_TARGET_DIR=target/nofeat cargo clippy -q $FEATURED --lib --no-default-features --locked -- -D warnings
    cargo clippy -q $CODECS --lib --locked --target aarch64-unknown-linux-gnu -- -D warnings
    [ -z "$NO_STD" ] || RUSTFLAGS="-D warnings" CARGO_TARGET_DIR=target/nostd cargo build -q $NO_STD --lib --no-default-features --locked --target thumbv7em-none-eabihf --target x86_64-unknown-none
    RUSTDOCFLAGS="-D warnings" cargo doc -q $CODECS --no-deps --locked

# The library builds with its minimum supported Rust (`rust-version` in Cargo.toml; installs it)
msrv:
    #!/usr/bin/env bash
    set -euo pipefail
    v=$(sed -n 's/^rust-version = "\(.*\)"$/\1/p' Cargo.toml)
    rustup toolchain install "$v" --profile minimal --no-self-update >/dev/null 2>&1
    CARGO_TARGET_DIR=target/msrv cargo "+$v" check -q $CODECS --lib --locked
    [ -z "$FEATURED" ] || CARGO_TARGET_DIR=target/msrv cargo "+$v" check -q $FEATURED --lib --no-default-features --locked
    echo "msrv: $(sed "s/-p //g" <<<"$CODECS")build with Rust $v"

# scripts/test.sh: the default build (runtime AVX2 dispatch; AMR-NB, LC3: baseline SSE2 kernels),
# without the dispatch (--cfg portable), and without any intrinsics (--cfg no_intrinsics: AMR-NB's
# vectors, LC3's tests on the kernels' portable bodies). One line per run, a failing run's whole log.
# The codec tests against their C oracles (fetched and cached in .cache/), in parallel
test: oracles
    @bash scripts/test.sh

# The tests and conformance on aarch64: cross-built, each test binary under qemu-aarch64 (the portable code; correctness only, qemu timing means nothing; C-oracle-only tests skipped; ~15 min)
test-aarch64: oracles
    @TARGET=aarch64 bash scripts/test.sh

# The SIMD kernels' differential tests under Miri (nightly; installs it): undefined behaviour in
# the intrinsics code fails the run
miri:
    @bash scripts/miri.sh

# The AMR vectors on a CPU without AVX2 (qemu-x86_64 -cpu Nehalem): the runtime dispatch's
# fallbacks as shipped (`portable` compiles the dispatch out instead; correctness only; ~8 min)
test-nehalem: oracles
    @TARGET=nehalem bash scripts/test.sh

# Fetch every oracle, vector set and test input (SHA-verified, cached in .cache/): what the
# tests, conformance, benches, fuzzing and mutation runs read
oracles: opencore vectors

# Download + SHA-verify the 3GPP test vectors (TS 26.074, TS 26.174) and reference C (TS 26.073, TS 26.173) into .cache/3gpp (never committed)
vectors:
    @bash scripts/vectors.sh

# Codec conformance, one summary line per run: each codec crate present, bit-exact vs its oracle (its conformance tests name the set: AMR the 3GPP vectors and reference C, LC3 liblc3 on the SIG operating points, Vorbis aoTuV's Ogg streams, sample-rate libsamplerate's process, callback and simple APIs; pinned deviations counted, not failed)
conform: oracles
    @bash scripts/conform.sh

# Decoder + encoder speed, Rust vs the legacy C (AMR: opencore -O3; LC3: liblc3 as distributions build it, -O3 -ffast-math, and strict; Vorbis: encoder only, aoTuV-Lancer, strict aoTuV and xiph's libvorbis), pinned to one core; µs/frame per mode (CRATE=<codec>, default the first present; BENCH=dec|enc; BENCH=all: every codec × side, the "all" lines (before/after a sweep); BENCH=stages: encoder and decoder µs/frame per stage, time attribution; BENCH=kern: ns/call per kernel, KERN=<substring> filters; AB=<ref>: ref vs working tree (B=<ref>: vs that ref; 3 reps per run), BENCH_MODE=<mode>: one mode only (each: per-mode table); with kern: min of 3 + ratio)
bench: oracles
    @bash scripts/bench.sh

# Disassemble one function (count, top instructions, listing in target/asm.s), e.g. 'ltpf.*dot16' (an AMR AVX2 copy: 'cor_h_tm.*avx2_copy')
[positional-arguments]
asm symbol:
    @bash scripts/asm.sh "$1"

# Rank the Rust codec's functions by sampled cycles (perf on the shipped build, inline frames resolved; the default and the portable build; CRATE=<codec>, BENCH=dec|enc|all, BENCH_MODE=<mode>, TOP=<n>)
perf: oracles
    @bash scripts/perf.sh

# Rank the Rust codec's functions by self cost (callgrind, no-inline copy; CRATE=<codec>, BENCH=dec|enc|all, BENCH_MODE=<mode>: one mode)
profile: oracles
    @bash scripts/profile.sh

# Fuzz one target, a product's (fuzz/<product>/) or all (nightly + cargo-fuzz, installed on first use), each codec vs its C oracle: AMR (nb_*, wb_*) the rfc4867 readers, the decoder and the encoder vs the 3GPP reference C, *_api: raw bits, PCM and synthetic signals, garbage files, no panic; lc3_decode_vs_c, lc3_encode_vs_c: the LC3 decoder and encoder vs liblc3; lc3_api: any configuration, PCM and bytes, no panic; vorbis_encode_vs_c: the Vorbis encoder vs aoTuV; vorbis_encode_api: any f32 and configuration, no panic, lewton decodes; lsr_vs_c: sample-rate vs strict libsamplerate (process and callback APIs); lsr_api: any call sequence, a panicking callback, no panic
[positional-arguments]
fuzz target="all" seconds="60": oracles
    @bash scripts/fuzz.sh "$1" "$2"

# Fetch + SHA-verify opencore-amr 0.1.6 and vo-amrwbenc 0.1.3 into .cache/opencore (C oracles + bench baselines)
opencore:
    @bash scripts/opencore.sh

# Regenerate the AMR crates' src/tables.rs from the opencore C tables (amr-wb's enc_tables.rs: vo-amrwbenc's; scripts/gen_tables.py; ROOT: write under it instead)
[positional-arguments]
amr-tables root="": opencore
    @bash scripts/tables.sh amr $1
