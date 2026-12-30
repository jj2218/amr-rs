# Sourced by the justfile and the codec scripts: the codec facts they share, derived from
# crates/ (a product export has a subset), never listed by hand.
# shellcheck shell=bash

# The codec crates present: crates/*/ but the -sys oracles.
codecs() { for c in crates/*/; do c=${c%/}; c=${c#crates/}; [[ $c == *-sys ]] || echo "$c"; done; }
first_codec() { codecs | head -1; }
# The codecs with cargo features (a `--no-default-features` pass in lint and test).
featured() { local c; for c in $(codecs); do grep -q '^\[features\]' "crates/$c/Cargo.toml" && echo "$c"; done; true; }
# The codecs that are `no_std` without their `std` feature (lint builds them for targets without std).
no_std() { local c; for c in $(codecs); do grep -q '^std = \[\]' "crates/$c/Cargo.toml" && echo "$c"; done; true; }
# The attribution: `trailer MSG` prints MSG with the commit trailer once (agents often end the
# message with it already: 89 of 299 commits had two); FOOTER ends a PR body.
TRAILER="Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>"
FOOTER="🤖 Generated with [Claude Code](https://claude.com/claude-code)"
trailer() { if grep -qiF "$TRAILER" <<<"$1"; then printf '%s\n' "$1"; else printf '%s\n\n%s\n' "$1" "$TRAILER"; fi; }
# The core the benches and perf pin to (BENCH_CPU; 2: a performance core on hybrid CPUs).
CPU=${BENCH_CPU:-2}
# A working perf, or nothing: Debian's `perf` wrapper refuses a host kernel it has no package
# for; perf_<ver> works then.
find_perf() {
    local p
    for p in perf $(compgen -c perf_ | grep -E '^perf_[0-9]' | sort -uV); do  # not perf_events below
        "$p" stat -e task-clock true >/dev/null 2>&1 && { echo "$p"; return; }
    done
    true
}
# `perf_events EVENT...`: user-space events for perf -e (hybrid CPUs: the P-core PMU's).
perf_events() {
    local e out=""
    for e in "$@"; do
        if [ -d /sys/bus/event_source/devices/cpu_core ]; then out+="${out:+,}cpu_core/$e/u"; else out+="${out:+,}$e:u"; fi
    done
    echo "$out"
}
# Stdin's crate names as cargo `-p` arguments, on one line.
p_args() { sed 's/^/-p /' | tr '\n' ' '; }
# Tests of the C oracles alone (they test no Rust): test.sh runs them once per change of their
# inputs, mutants.sh never (a mutant can't fail them).
C_ONLY=(c_oracle_with_homing_is_bit_exact c_encoder_oracle_with_homing_is_bit_exact
    c_encoder_oracle_sync c_decoders_on_vectors reference_encoder_on_vectors
    vo_amrwbenc_on_vectors no_vector_has_no_data_mid_speech spike_hashes oracle_hashes)
# Whether a codec has a decoder (vorbis-enc and sample-rate don't): BENCH=dec runs only for those.
has_decoder() { grep -rqs 'pub struct Decoder\b' "crates/$1/src"; }
# The sides BENCH=all runs for a codec.
sides() { if has_decoder "$1"; then echo dec enc; else echo enc; fi; }
# `by_side SCRIPT`: BENCH=all runs SCRIPT once per codec × side, then exits; another BENCH but
# dec, enc or unset fails (perf, profile).
by_side() {
    if [ "${BENCH:-}" = all ]; then
        local c b
        for c in $(codecs); do for b in $(sides "$c"); do CRATE=$c BENCH=$b bash "$1"; done; done
        exit
    fi
    case ${BENCH:-} in "" | dec | enc) ;; *) echo "$(basename "$1" .sh): BENCH=dec|enc|all" >&2; exit 1 ;; esac
}
# Builds crate $1's `codec` bench (the caller's RUSTFLAGS and CARGO_TARGET_DIR) and prints its
# executable, absolute (cargo prints it relative to the current directory); nothing if the build
# failed (callers test it with -x, and print their own message).
bench_exe() {
    local exe
    exe=$(cargo bench -p "$1" --bench codec --no-run 2>&1 | sed -n 's/.*Executable .*(\(.*\)).*/\1/p' | tail -1)
    [ -n "$exe" ] || return 0
    case $exe in /*) echo "$exe" ;; *) echo "$PWD/$exe" ;; esac
}
