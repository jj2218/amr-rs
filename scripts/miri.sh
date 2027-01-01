#!/usr/bin/env bash
# `just miri`: the SIMD kernels' differential tests (each kernel against its portable body, no
# C) under Miri on nightly, built with AVX2 so the runtime dispatch takes the AVX2 copies; amr-nb's
# SSE2 kernels run as called (every path). Not covered: lc3's NEON (x86_64 only here) and the
# dispatch's non-AVX2 fallbacks, which are the portable bodies. Undefined behaviour (an
# out-of-bounds or misaligned access) fails the run, and so does a name that matches no test.
# One line per crate.
set -euo pipefail
cd "$(dirname "$0")/.."
rustup +nightly component list --installed | grep -q '^miri' || rustup +nightly component add miri
# oracle: some kernel tests share a module with the C differential tests (not run here);
# ignore-leaks: tests `Box::leak` the `'static` tables the kernels take
export RUSTFLAGS="-C target-feature=+avx2 --cfg oracle" CARGO_TARGET_DIR=target/miri MIRIFLAGS=-Zmiri-ignore-leaks
# crate: its kernel tests (the lib tests' names)
tests=(
    "amr-nb:transpose8_is_the_transpose vq_subvec_sse2_is_the_lane_form syn_blocks_is_the_array_form residu_block_is_the_array_form pred_block_is_the_array_form dots4_is_the_array_form comp_corr_lags_is_the_array_form norm_lags_is_the_array_form"
    "amr-wb:oversamp_interpolate_matches_portable hist_terms_matches_direct_sum fir32_matches_portable phase_conv_matches_portable dots4_matches_portable norm_lags_matches_portable"
    "lc3:dots_exact correlate_exact lanes_above_is_the_mask"
    "sample-rate:avx2_kernels_do_the_blocks"
)
rc=0
for t in "${tests[@]}"; do
    c=${t%%:*}
    [ -d "crates/$c" ] || continue
    # shellcheck disable=SC2206 # the names are words
    names=(${t#*:})
    if out=$(cargo +nightly miri test -q -p "$c" --lib -- "${names[@]}" 2>&1); then
        n=$(grep -o '[0-9]* passed' <<<"$out" | awk '{s += $1} END {print s+0}')
        if [ "$n" -ge "${#names[@]}" ]; then
            echo "miri: $c ok ($n passed)"
        else
            echo "miri: $c FAILED: $n passed of ${#names[@]} names (a renamed or cfg-hidden test?)"; rc=1
        fi
    else
        echo "miri: $c FAILED:"; echo "$out" | tail -40; rc=1
    fi
done
exit $rc
