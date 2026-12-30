#!/usr/bin/env bash
# `just conform`: each codec crate present, its conformance tests in release, one summary line per
# run (the tests print them, each starting `conform: `, so rewording one keeps it shown; pinned
# deviations are counted there, not failed). Exits non-zero if any test failed or printed no
# summary line; a failing run's panics are shown, with their messages.
set -uo pipefail
cd "$(dirname "$0")/.."
rc=0
# run <crate> <cargo test args...>
run() {
    local crate=$1 out
    shift
    [ -d "crates/$crate" ] || return 0
    out=$(cargo test -q --release -p "$crate" "$@" -- --nocapture 2>&1)
    local st=$?
    grep "conform: " <<<"$out" | sed -E "s/^\.*conform: //"
    if [ $st -ne 0 ] || ! grep -q "conform: " <<<"$out"; then
        grep -A3 "panicked" <<<"$out"  # the panic and its message
        echo "conform: $crate $* FAILED (exit $st)"
        rc=1
    fi
}
run amr-nb --test conformance
NB_STRESS_STREAMS=200 run amr-nb --test vs_ref
run amr-wb --test conformance
run amr-wb --test enc_conformance
WB_STRESS_STREAMS=200 run amr-wb --test vs_ref
run amr-wb --test enc_vs_ref
run lc3 --test conformance
run lc3 --test vs_c
# the C-oracle unit tests are behind cfg(oracle) (not in the published .crate)
oracle() { RUSTFLAGS="${RUSTFLAGS:-} --cfg oracle" CARGO_TARGET_DIR=target/conform-oracle run "$@"; }
oracle vorbis-enc --lib analysis::vs_c
oracle sample-rate --lib vs_c
exit $rc
