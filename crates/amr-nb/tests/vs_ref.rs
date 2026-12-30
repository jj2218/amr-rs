//! Whole-decoder differential tests against the TS 26.073 reference C on stress streams the
//! vectors don't have: corrupted and random bits (loud, clipping signals), bad and degraded
//! frames, SID and NO_DATA sequences, mode switching on every frame (`common::stress`). One
//! summary line per stream class. `NB_STRESS_STREAMS=<n>` runs more streams per class (default
//! 40).
mod common;

use amr_nb::rfc4867::Frame;
use amr_nb::{Decoder, L_FRAME};
use common::stress::{Mix, encoded, pool, stream};
use common::testutil::{Rng, env};

/// Decodes `frames` with both decoders; the first differing frame, if any.
#[must_use]
fn first_divergence(frames: &[Frame]) -> Option<usize> {
    let mut rust = Decoder::new();
    let mut c = ref26073_sys::Decoder::new();
    let (mut a, mut b) = ([0i16; L_FRAME], [0i16; L_FRAME]);
    frames.iter().position(|f| {
        rust.decode(f.frame_type, f.mode, &f.bits, &mut a);
        c.decode(f.frame_type as i32, f.mode as i32, &f.bits, &mut b);
        a != b
    })
}

/// Runs `n` streams of one class (`make`: a seed's frames); how many differ.
fn class(name: &str, n: u64, make: impl Fn(u64) -> Vec<Frame>) -> usize {
    let mut bad = Vec::new();
    for seed in 1..=n {
        let frames = make(seed);
        if let Some(at) = first_divergence(&frames) {
            let ctx: Vec<String> = frames[at.saturating_sub(2)..=at]
                .iter()
                .map(|f| format!("{:?}/{:?}", f.frame_type, f.mode))
                .collect();
            bad.push(format!("seed {seed}: frame {at} ({})", ctx.join(", ")));
        }
    }
    println!(
        "conform: amr-nb vs ref26073, {name}: {}/{n} streams bit-exact",
        n as usize - bad.len()
    );
    for b in bad.iter().take(3) {
        println!("conform:   differs: {b}");
    }
    bad.len()
}

#[test]
fn stress_streams_match_reference() {
    let n = env("NB_STRESS_STREAMS", 40);
    let pool = pool();
    let mut failing = 0;
    for k in 0..8u64 {
        let mix = Mix {
            bad_frames: k & 1 != 0,
            dtx: k & 2 != 0,
            random_bits: k & 4 != 0,
        };
        failing += class(&format!("{mix:?}"), n, |seed| {
            stream(&mut Rng::new(seed * 8 + k), &pool, 120, mix)
        });
    }
    assert_eq!(failing, 0, "streams differ from the reference");
}

#[test]
fn encoded_synthetic_signals_match_reference() {
    let n = env("NB_STRESS_STREAMS", 40);
    let failing = class("encoded synthetic signals", n, |seed| {
        encoded(&mut Rng::new(seed), 300)
    });
    assert_eq!(failing, 0, "streams differ from the reference");
}
