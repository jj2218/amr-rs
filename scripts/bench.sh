#!/usr/bin/env bash
# CRATE=<crate> (default the first codec present): which codec (lc3: vs liblc3's distribution and strict builds). Build its benchmark once and run it pinned to one core (less noise on laptops).
# BENCH=kern: ns per call of the hot encoder kernels, Rust vs C (an ignored lib test).
# AB=<git ref>: that ref (A) vs the working tree (B; B=<git ref>: that ref instead, e.g. two
# `git stash create` snapshots of consecutive steps), 3 runs per side in the order A B, B A, A B,
# of the "all" line (BENCH=enc by default; BENCH_MODE=<mode>: only that mode, e.g. 122), then
# `B/A` of the median Rust/C ratios (> 1: B faster; the C drifts with temperature, the ratio
# doesn't). BENCH_MODE=each: every mode in one run, then that per mode.
# AB=<ref> COUNT=1 (lc3, sample-rate): per mode, instructions and cycles of the Rust side (see below).
# AB=<ref> BENCH=kern: per kernel, min ns over 3 interleaved runs of each side, and B/A.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/lib.sh
crate=${CRATE:-$(first_codec)}  # CRATE=<codec>: another one present
# A pinned core shared with other load (parallel agents on BENCH_CPU=2) times that load too.
load=$(cut -d' ' -f1 /proc/loadavg 2>/dev/null || echo 0)
awk -v l="$load" -v n="$(nproc)" 'BEGIN {exit !(l > n)}' \
    && echo "bench: warning: load $load over $(nproc) cores: the numbers time the other load too" >&2
# BENCH=all: every codec × side, its "all" line only: a sweep's before/after (run on each tree).
if [ "${BENCH:-}" = all ]; then
    [ -z "${AB:-}" ] || { echo "bench: BENCH=all doesn't take AB= (run it on each tree)" >&2; exit 1; }
    for c in $(codecs); do for b in $(sides "$c"); do
        printf '%-6s %s %s\n' "$c" "$b" "$(env -u BENCH_MODE CRATE=$c BENCH=$b bash "$0" | grep '^all ' || echo failed)"
    done; done
    exit
fi
# BENCH=stages: the encoder's and decoder's µs per frame per stage (`--cfg codec_stages` timers,
# mean of all reps, timer overhead included): time attribution per stage (`just perf`: per function).
if [ "${BENCH:-}" = stages ]; then
    grep -q codec_stages "crates/$crate/benches/codec.rs" \
        || { echo "bench: $crate has no stage timers (BENCH=stages: amr-nb, amr-wb)" >&2; exit 1; }
    export RUSTFLAGS="${RUSTFLAGS:-} --cfg codec_stages" CARGO_TARGET_DIR="$PWD/target/stages"
    unset BENCH
    exe=$(bench_exe "$crate")
    [ -x "$exe" ] || { echo "bench: could not build the stage-timed benchmark" >&2; exit 1; }
    taskset -c "$CPU" "$exe" | grep "^stages"
    exit
fi
# BENCH_MODE=all is the default (every mode, the "all" line).
[ "${BENCH_MODE:-}" = all ] && unset BENCH_MODE
# The portable build gets its own target dirs (as in `just test`), so switching paths doesn't
# rebuild the fat-LTO binaries each time.
ab=target/ab
case "${RUSTFLAGS:-}" in *portable*)
    export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target/portable}"; ab=target/ab-portable ;; esac
# kernel_timing compares with the C oracle: `--cfg oracle` (as `just test`), else 0 tests run;
# "running 0 tests" fails the run rather than print nothing
kern() { RUSTFLAGS="${RUSTFLAGS:-} --cfg oracle" taskset -c "$CPU" cargo test -q \
    --release -p "$crate" --lib kernel_timing -- --ignored --nocapture 2>&1 |
    grep -E " ns$|error|panicked|running 0 tests" | sed 's/running 0 tests/error: no kernel_timing test ran/'; }
if [ -n "${AB:-}" ]; then
    # COUNT=1 subtracts the setup's count (BENCH_IMPL=none): only benches that time one side alone
    [ -z "${COUNT:-}" ] || grep -q BENCH_IMPL "crates/$crate/benches/codec.rs" \
        || { echo "bench: COUNT=1 needs a bench with BENCH_IMPL ($crate's has none)" >&2; exit 1; }
    # best of 3 reps per run: the A/B takes the median of 3 interleaved runs (15: ~50 min)
    export BENCH_REPS=${BENCH_REPS:-3}
    src=target/ab-src
    git worktree remove --force "$src" 2>/dev/null || rm -rf "$src"
    git worktree add -q --detach "$src" "$AB"
    trap 'git worktree remove --force "$src"' EXIT
    ln -s "$PWD/.cache" "$src/.cache"
    if [ -n "${B:-}" ]; then
        bsrc=target/ab-src-b
        git worktree remove --force "$bsrc" 2>/dev/null || rm -rf "$bsrc"
        git worktree add -q --detach "$bsrc" "$B"
        trap 'git worktree remove --force "$src"; git worktree remove --force "$bsrc"' EXIT
        ln -s "$PWD/.cache" "$bsrc/.cache"
    fi
    if [ "${BENCH:-}" = kern ]; then
        [ -z "${B:-}" ] || { echo "bench: B=<ref> is not supported with BENCH=kern (side B is the working tree)" >&2; exit 1; }
        for r in 1 2 3; do
            a=$(cd "$src" && CARGO_TARGET_DIR="$OLDPWD/$ab" kern) \
                || { echo "bench: $AB has no kernel_timing test (or it failed)" >&2; exit 1; }
            b=$(kern) || { echo "bench: kernel_timing failed in the working tree" >&2; exit 1; }
            sed 's/^/A /' <<<"$a"; sed 's/^/B /' <<<"$b"
        done | awk -v kf="${KERN:-}" '/error|panicked/ {print; bad=1; next}
            { side=$1; ns=$(NF-1); name=$0; sub(/^[AB] +/, "", name); sub(/ +[0-9.]+ ns$/, "", name)
              if (kf != "" && index(name, kf) == 0) next
              k=side SUBSEP name; if (!(k in m) || ns < m[k]) m[k]=ns
              if (!(name in seen)) { seen[name]=1; order[++n]=name } }
            END { if (bad) exit 1
              printf "%-22s %9s %9s  %5s\n", "kernel (min of 3)", "A ns", "B ns", "B/A"
              for (i=1; i<=n; i++) { a=m["A" SUBSEP order[i]]; b=m["B" SUBSEP order[i]]
                printf "%-22s %9.1f %9s  %5s\n", order[i], a, (b=="" ? "-" : sprintf("%.1f", b)),
                    (b=="" || a==0 ? "-" : sprintf("%.2f", b/a)) } }'
        exit
    fi
    # sides per run: A B, B A, A B (the first run is slow, a warm-up: not always A's)
    order() { [ "$1" = 2 ] && echo "B A" || echo "A B"; }
    # awk: the median of r[k, 1..n[k]]
    med='function med(k,  i, j, t, a) { for (i=1; i<=n[k]; i++) a[i]=r[k, i]
        for (i=1; i<=n[k]; i++) for (j=i+1; j<=n[k]; j++) if (a[j]<a[i]) { t=a[i]; a[i]=a[j]; a[j]=t }
        return a[int((n[k]+1)/2)] }'
    if [ -n "${B:-}" ]; then
        b=$(cd "$bsrc" && CARGO_TARGET_DIR="$OLDPWD/$ab-b" bench_exe "$crate")
    else
        b=$(bench_exe "$crate")
    fi
    a=$(cd "$src" && CARGO_TARGET_DIR="$OLDPWD/$ab" bench_exe "$crate")
    # COUNT=1 (both trees' benches with BENCH_IMPL): per mode (the bench's list: lc3 the two
    # points, BENCH_GRID=1 the 20-mode grid; MODES="8k2.5 48k10": those), the Rust side's user instructions and cycles
    # (perf stat, P-core) minus its own setup's (BENCH_IMPL=none), min of 3 interleaved runs, and B/A
    # (< 1: B cheaper). Load-proof; noise ±1-2%. Without perf: callgrind's instructions, one run
    # (deterministic), no cycles columns.
    [ -f "$a" ] && [ -x "$a" ] && [ -f "$b" ] || { echo "bench: AB build failed (does ${B:+$B or }$AB have the codec bench? a git stash create snapshot leaves out untracked files: git add them)" >&2; exit 1; }
    if [ -n "${COUNT:-}" ]; then
        ev=$(perf_events instructions cycles)
        # perf missing or blocked ("<not supported>"): callgrind's instruction count (no cycles
        # columns), else fail rather than print 0.0 and -nan
        perf=$(find_perf)
        # (the output captured first: `grep -q` closing the pipe early fails perf under pipefail)
        probe=$([ -z "$perf" ] || "$perf" stat -x, -e "$ev" true 2>&1 >/dev/null || true)
        if ! grep -qE '^[0-9]+,' <<<"$probe"; then
            command -v valgrind >/dev/null || { echo "bench: COUNT=1 needs perf stat (linux-tools; on \
the HOST: sudo sysctl -w kernel.perf_event_paranoid=2) or valgrind" >&2; exit 1; }
            echo "bench: perf stat unavailable: callgrind instructions, no cycles" >&2
            perf=""
        fi
        # the bench's own mode list (its message for an unknown BENCH_MODE)
        # (it exits non-zero on the unknown mode: not this script's failure)
        modes=${MODES:-$( (BENCH_MODE=? "$b" || true) 2>&1 >/dev/null | sed -n 's/.*(\(points: \)\{0,1\}\(.*\))$/\2/p')}
        [ -n "$modes" ] || { echo "bench: COUNT=1: $crate's bench lists no modes" >&2; exit 1; }
        export BENCH_GRID=1  # every mode name resolves (the two default points are in the grid)
        one() {
            if [ -z "$perf" ]; then
                # (callgrind prints a count for a crashed run too: its exit status decides)
                local o
                o=$(BENCH_MODE=$2 BENCH_IMPL=$3 valgrind --tool=callgrind --callgrind-out-file=/dev/null \
                    "$1" 2>&1 >/dev/null) && awk '/Collected :/ {print $NF, 1}' <<<"$o"
                return
            fi
            BENCH_MODE=$2 BENCH_IMPL=$3 taskset -c "$CPU" "$perf" stat -x, -e "$ev" "$1" \
                2>&1 >/dev/null | awk -F, '{v[NR] = $1} END {print v[1], v[2]}'
        }
        reps="1 2 3"; [ -n "$perf" ] || reps=1
        for m in $modes; do for _ in $reps; do
            echo "$m NA $(one "$a" "$m" none)"; echo "$m NB $(one "$b" "$m" none)"; echo "$m A $(one "$a" "$m" rust)"; echo "$m B $(one "$b" "$m" rust)"
        done; done | awk -v cyc=$([ -n "$perf" ] && echo 1 || echo 0) 'NF < 4 {print "bench: COUNT=1: " $1 " " $2 ": no count (the run failed)" > "/dev/stderr"; bad = 1; exit 1}
            {k = $1 " " $2; if (!(k in i) || $3 < i[k]) i[k] = $3; if (!(k in c) || $4 < c[k]) c[k] = $4
                if (!($1 in s)) {s[$1] = 1; o[++n] = $1}}
            END {if (bad) exit 1
                printf "%-7s %8s %8s %6s", "mode", "A Minst", "B Minst", "B/A"
                if (cyc) printf " | %8s %8s %6s", "A Mcyc", "B Mcyc", "B/A"
                printf "\n"
                for (j = 1; j <= n; j++) {m = o[j]; ia = i[m " A"] - i[m " NA"]; ib = i[m " B"] - i[m " NB"]
                    ca = c[m " A"] - c[m " NA"]; cb = c[m " B"] - c[m " NB"]
                    printf "%-7s %8.1f %8.1f %6.3f", m, ia / 1e6, ib / 1e6, ib / ia
                    if (cyc) printf " | %8.1f %8.1f %6.3f", ca / 1e6, cb / 1e6, cb / ca
                    printf "\n"}}'
        exit
    fi
    if [ "${BENCH_MODE:-}" = each ]; then
        for r in 1 2 3; do for v in $(order $r); do
            exe=$a; [ $v = B ] && exe=$b
            BENCH=${BENCH:-enc} env -u BENCH_MODE taskset -c "$CPU" "$exe" |
                awk -v v=$v '$4 ~ /x$/ {print v, $1, $2/$3}'
        done; done | awk "$med"'{ k=$1 SUBSEP $2; n[k]++; r[k, n[k]]=$3; if (!($2 in seen)) { seen[$2]=1; o[++m]=$2 } }
            END { printf "%-5s %7s %7s  %6s\n", "mode", "A x", "B x", "B/A"
                for (i=1; i<=m; i++) { ra=med("A" SUBSEP o[i]); rb=med("B" SUBSEP o[i])
                    printf "%-5s %6.2fx %6.2fx  %6.3f\n", o[i], 1/ra, 1/rb, ra/rb } }'
        exit
    fi
    for r in 1 2 3; do for v in $(order $r); do
        exe=$a; [ $v = B ] && exe=$b
        BENCH=${BENCH:-enc} taskset -c "$CPU" "$exe" | { grep -E "^${BENCH_MODE:-all} " || { echo "bench: no '${BENCH_MODE:-all}' line" >&2; exit 1; }; } |
            awk -v v=$v '{printf "%s rust %s  c %s  %s\n", v, $2, $3, $4}'
    done; done | awk "$med"'{ print; k=$1; n[k]++; r[k, n[k]] = $3 / $5 }
        END { if (n["A"] && n["B"]) printf "B/A %.3f (median Rust/C time per side)\n", med("A")/med("B") }'
    exit
fi
if [ "${BENCH:-}" = kern ]; then
    kern
    exit
fi
exe=$(bench_exe "$crate")
[ -x "$exe" ] || { echo "bench: could not locate the benchmark binary" >&2; exit 1; }
taskset -c "$CPU" "$exe"
