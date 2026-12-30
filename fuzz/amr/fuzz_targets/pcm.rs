//! PCM for the encoder targets, from a fuzzer's bytes: a run of segments, each led by its mode
//! byte. Below 0x80: one frame of little-endian samples, encoded `reps` times in a row and
//! shifted right by `shift` (repeats and quiet frames let short inputs reach the end of the DTX
//! hangover and the SID frames). From 0x80: a synthetic signal (`Synth`: pulse trains, squares,
//! ...; what random samples never are) in 6 bytes, held for up to 64 frames.

#[allow(dead_code)] // the signals are used here, not the rest
#[path = "../../../crates/amr-nb/src/testutil.rs"]
mod testutil;
use testutil::{Rng, Synth};

/// Frames per input: enough for the DTX hangover and the first SID updates; more (a few bytes
/// make 64) stall the fuzzer, at ~300 frames a second with the reference.
const MAX_FRAMES: usize = 50;

/// Calls `f` with each frame (its mode byte's low 7 bits, `L` samples), `MAX_FRAMES` at most,
/// until it returns false.
pub fn frames<const L: usize>(
    mut data: &[u8],
    reps: usize,
    shift: u8,
    mut f: impl FnMut(u8, &[i16; L]) -> bool,
) {
    let mut left = MAX_FRAMES;
    let mut f = |mode, pcm: &_| {
        left -= 1;
        f(mode, pcm) && left > 0
    };
    while let Some((&m, rest)) = data.split_first() {
        let mode = m & 0x7f;
        if m < 0x80 {
            let Some((raw, rest)) = rest.split_at_checked(2 * L) else {
                return;
            };
            data = rest;
            let pcm: [i16; L] =
                std::array::from_fn(|i| i16::from_le_bytes([raw[2 * i], raw[2 * i + 1]]) >> shift);
            for _ in 0..reps {
                if !f(mode, &pcm) {
                    return;
                }
            }
        } else {
            let Some((&[kind, p0, p1, a0, a1, n], rest)) = rest.split_first_chunk() else {
                return;
            };
            data = rest;
            let period = 1 + usize::from(u16::from_le_bytes([p0, p1]) % 1024);
            // half of the amplitudes full scale
            let amp = if kind & 0x80 != 0 {
                32767
            } else {
                i16::from_le_bytes([a0, a1]).max(-32767)
            };
            let synth = match kind & 7 {
                0 | 1 => Synth::Pulses(period, amp, kind & 1 != 0),
                2 => Synth::Square(period, amp, -amp),
                3 => Synth::Square(period, amp, !amp),
                4 => Synth::Saw(period + 1, amp),
                5 => Synth::Signs(amp),
                6 => Synth::Dc(amp),
                _ => {
                    // tones spread over a band from f = p0 / 512 on
                    let (lo, step) = (f64::from(p0) / 512.0, f64::from(p1) / 4096.0);
                    let count = 1 + a0 % 12;
                    let a = 32767.0 / f64::from(1 + a1 % 32);
                    let tone = |k| ((lo + step * f64::from(k)).min(0.5), a);
                    Synth::Tones((0..count).map(tone).collect())
                }
            };
            let mut g = Rng::new(u64::from(n));
            for k in 0..=usize::from(n % 64) {
                if !f(mode, &std::array::from_fn(|i| synth.at(&mut g, k * L + i))) {
                    return;
                }
            }
        }
    }
}
