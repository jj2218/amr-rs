//! The codec's output on a synthetic stream, as one hash per DTX setting: any build on any target
//! gives the same bits (the comparison with the 3GPP reference C needs downloads and stays in
//! the repository). A difference means this build is not bit-exact: please report it.
use amr_wb::{Decoder, Dtx, Encoder, L_FRAME, Mode, RxFrameType};

#[path = "../src/testutil.rs"]
#[allow(dead_code)] // a part of it
mod testutil;
use testutil::Rng;

/// Frame `f` of a signal made with integers only (no libm): decaying pulses at a gliding pitch
/// over noise, a pause (DTX) in every third second, clipping now and then, and three encoder
/// homing frames (the codec resets) in a row now and then.
fn frame<const N: usize>(g: &mut Rng, f: usize, y: &mut [i32; 2]) -> [i16; N] {
    if f % 170 >= 167 {
        return [8; N];
    }
    let pause = f / 50 % 3 == 2;
    let (period, gain) = (N / 4 + f % 90, [900, 6000, 40_000][f / 7 % 3]);
    std::array::from_fn(|i| {
        let pulse = if !pause && i % period == 0 { gain } else { 0 };
        let noise = (g.u64() >> 54) as i32 - 512;
        // a resonance near a quarter of the band: y = 1.4 y' - 0.85 y'' + x
        let x = pulse + if pause { noise >> 6 } else { noise };
        let v = (y[0] * 1434 - y[1] * 870) / 1024 + x;
        *y = [v, y[0]];
        v.clamp(-32768, 32767) as i16
    })
}

/// FNV-1a, 64 bits, of little-endian samples.
fn hash(h: &mut u64, v: &[i16]) {
    for b in v.iter().flat_map(|x| x.to_le_bytes()) {
        *h = (*h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
    }
}

#[test]
fn output_is_pinned() {
    use RxFrameType::*;
    // (no NO_DATA during speech: there the decoder is deliberately not the reference's)
    let lost = [SpeechProbablyDegraded, SpeechLost, SpeechBad, SidBad];
    for (dtx, want) in [
        (Dtx::Off, 0xeafb_fac7_aed0_3f78),
        (Dtx::On, 0x4864_265e_fbf1_1992),
    ] {
        let (mut enc, mut dec) = (Encoder::new(dtx), Decoder::new());
        let (mut g, mut y, mut h) = (Rng::new(1), [0; 2], 0xcbf2_9ce4_8422_2325);
        for f in 0..600 {
            let mode = Mode::ALL[f / 3 % Mode::ALL.len()];
            let mut coded = enc.encode(mode, &frame(&mut g, f, &mut y));
            hash(&mut h, &[coded.frame_type as i16]);
            hash(&mut h, &coded.bits);
            if f % 11 == 10 {
                coded.frame_type = lost[f / 11 % lost.len()];
            }
            let mut out = [0; L_FRAME];
            dec.decode_frame(&coded, &mut out);
            hash(&mut h, &out);
        }
        assert_eq!(h, want, "{dtx:?}: {h:#018x}");
    }
}
