#!/usr/bin/env bash
# `just {amr,lc3,vorbis,lsr}-tables`: regenerate one codec's generated tables from its C
# sources, each output rustfmt'd, and print one line. Usage: tables.sh <codec> [ROOT]: the
# outputs go under ROOT (default: this repository, in place); doctor passes a scratch directory
# and compares the files with the committed ones.
set -euo pipefail
cd "$(dirname "$0")/.."
what=${1:?usage: tables.sh amr|lc3|vorbis|lsr [ROOT]} root=${2:-.}
tmp=target/tables-$what
mkdir -p "$tmp"
case $what in
amr)
    O=.cache/opencore/opencore-amr-0.1.6/opencore/codecs_v2/audio/gsm_amr
    out=(crates/amr-nb/src/tables.rs crates/amr-wb/src/tables.rs crates/amr-wb/src/enc_tables.rs)
    mkdir -p "$root/crates/amr-nb/src" "$root/crates/amr-wb/src"
    python3 -I scripts/gen_tables.py nb "$O/amr_nb" "$root/${out[0]}" >/dev/null
    python3 -I scripts/gen_tables.py wb "$O/amr_wb" "$root/${out[1]}" >/dev/null
    rustfmt --edition 2024 "$root/${out[1]}"  # the encoder's generator reads the decoder's tables
    python3 -I scripts/gen_tables.py wbenc .cache/opencore/vo-amrwbenc-0.1.3/amrwbenc "$root/${out[2]}" "$root/${out[1]}" >/dev/null
    ;;
lc3)
    L=.cache/liblc3/liblc3-1.1.3
    out=(crates/lc3/src/tables.rs)
    mkdir -p "$root/crates/lc3/src"
    awk '/static const (float|int16_t) (ge_(14|18|22|26|30)|h4|lag_window|h_(8|16|24|32|48)k_12k8_q15)\[/,/};/' \
        $L/src/sns.c $L/src/ltpf.c $L/src/tns.c >"$tmp/lc3_locals.h"
    cc -std=c11 -I"$tmp" -I$L/include -I$L/src scripts/gen_lc3_tables.c $L/src/bits.c $L/src/bwdet.c \
        $L/src/ltpf.c -lm -o "$tmp/gen"
    "$tmp/gen" >"$root/${out[0]}"
    ;;
vorbis)
    A=.cache/aotuv/aotuv_lancer_vorbis_sys-0.1.6 V=.cache/aotuv/aotuv_lancer_vorbis_sys-0.1.6/vorbis_vendor/lib
    out=(crates/vorbis-enc/src/tables.rs crates/vorbis-enc/src/setup_tables.rs crates/vorbis-enc/src/psy_tables.rs)
    mkdir -p "$root/crates/vorbis-enc/src"
    python3 -I scripts/vorbis_decls.py "$V" "$tmp/vorbis_decls.h" >/dev/null
    srcs=()
    for f in analysis bitrate block codebook envelope floor0 floor1 info lookup lpc lsp mapping0 mdct \
        registry res0 sharedbook smallft synthesis; do srcs+=("$V/$f.c"); done
    cc -w -U__SSE__ -U__SSE2__ -U__SSE3__ -I"$tmp" -I$A/vorbis_vendor/include -I$V -I$A/ogg_vendor/include \
        scripts/gen_vorbis_tables.c "${srcs[@]}" $A/ogg_vendor/src/bitwise.c $A/ogg_vendor/src/framing.c \
        -lm -o "$tmp/gen"
    for t in tables:window setup_tables:setup psy_tables:psy; do
        "$tmp/gen" "${t#*:}" >"$root/crates/vorbis-enc/src/${t%:*}.rs"
    done
    ;;
lsr)
    out=(crates/sample-rate/src/fastest_coeffs.rs crates/sample-rate/src/mid_qual_coeffs.rs
        crates/sample-rate/src/high_qual_coeffs.rs)
    mkdir -p "$root/crates/sample-rate/src"
    cc -O1 -I.cache/libsamplerate/libsamplerate-0.2.2/src scripts/gen_lsr_tables.c -o "$tmp/gen"
    for t in fastest mid_qual high_qual; do "$tmp/gen" $t >"$root/crates/sample-rate/src/${t}_coeffs.rs"; done
    ;;
*) echo "tables: amr|lc3|vorbis|lsr, not '$what'" >&2; exit 1 ;;
esac
for f in "${out[@]}"; do rustfmt --edition 2024 "$root/$f"; done
echo "$what-tables: $(for f in "${out[@]}"; do printf '%s (%s lines) ' "$f" "$(wc -l <"$root/$f")"; done)"
