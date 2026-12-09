# Sourced by the codec scripts (bench, perf, profile, asm): the codec facts they share, derived
# from crates/ (a product export has a subset), never listed by hand.
# shellcheck shell=bash

# The codec crates present: crates/*/ but the -sys oracles.
codecs() { for c in crates/*/; do c=${c%/}; c=${c#crates/}; [[ $c == *-sys ]] || echo "$c"; done; }
first_codec() { codecs | head -1; }
# Tests of the C oracles alone (they test no Rust): test.sh runs them once per change of their
# inputs, mutants.sh never (a mutant can't fail them).
C_ONLY=(c_oracle_with_homing_is_bit_exact c_encoder_oracle_with_homing_is_bit_exact
    c_encoder_oracle_sync c_decoders_on_vectors reference_encoder_on_vectors
    vo_amrwbenc_on_vectors no_vector_has_no_data_mid_speech spike_hashes oracle_hashes)
# Whether a codec has a decoder (vorbis-enc and sample-rate don't): BENCH=dec runs only for those.
has_decoder() { grep -rqs 'pub struct Decoder\b' "crates/$1/src"; }
# The sides BENCH=all runs for a codec.
sides() { if has_decoder "$1"; then echo dec enc; else echo enc; fi; }
# Builds crate $1's `codec` bench (the caller's RUSTFLAGS and CARGO_TARGET_DIR) and prints its
# executable, absolute (cargo prints it relative to the current directory); nothing if the build
# failed (callers test it with -x, and print their own message).
bench_exe() {
    local exe
    exe=$(cargo bench -p "$1" --bench codec --no-run 2>&1 | sed -n 's/.*Executable .*(\(.*\)).*/\1/p' | tail -1)
    [ -n "$exe" ] || return 0
    case $exe in /*) echo "$exe" ;; *) echo "$PWD/$exe" ;; esac
}
