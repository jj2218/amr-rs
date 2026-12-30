//! Stress streams for the decoder's differential test: real vector frames with flipped bits,
//! random and all-ones bits, every frame type, mode switching (amr-wb's, without its NO_DATA
//! rule: nothing is excluded here but homing frames, which the reference's wrapper lacks).

use super::cases;
use super::testutil::{Rng, Synth};
use amr_nb::rfc4867::Frame;
use amr_nb::{Decoder, Dtx, Encoder, L_FRAME, MAX_SERIAL_SIZE, Mode, RxFrameType, SID_BITS};

/// Which frame types and bits a stream draws from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Mix {
    /// Bad and degraded speech frames, onsets.
    pub bad_frames: bool,
    /// SID and NO_DATA frames.
    pub dtx: bool,
    /// Random and all-ones bits (else real frames with a few flipped bits).
    pub random_bits: bool,
}

/// Whether a freshly reset decoder takes `f` for a homing frame (the first-subframe test, the
/// wider one).
fn is_homing(f: &Frame) -> bool {
    let mut pcm = [0i16; L_FRAME];
    Decoder::new().decode(f.frame_type, f.mode, &f.bits, &mut pcm);
    pcm == [0x0008; L_FRAME]
}

/// Real good frames per mode (the single-mode vectors): the source of realistic bits.
pub fn pool() -> [Vec<Frame>; 8] {
    let mut pool: [Vec<Frame>; 8] = Default::default();
    for c in cases().iter().filter(|c| c.name.starts_with("nodtx/")) {
        if c.frames.windows(2).any(|w| w[0].mode != w[1].mode) {
            continue; // T21: mode switching
        }
        for f in c.frames.iter().take(200) {
            if let (RxFrameType::SpeechGood, Some(mode)) = (f.frame_type, f.mode) {
                pool[mode as usize].push(Frame {
                    frame_type: f.frame_type,
                    mode,
                    bits: f.bits,
                });
            }
        }
    }
    pool
}

/// One stream of `n` frames.
pub fn stream(rng: &mut Rng, pool: &[Vec<Frame>; 8], n: usize, mix: Mix) -> Vec<Frame> {
    use RxFrameType::*;
    let switching = rng.chance(30);
    let mut mode = rng.below(8) as usize;
    let mut dtx_left = 0;
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        if switching {
            mode = rng.below(8) as usize;
        }
        let mut frame_type = if dtx_left > 0 {
            dtx_left -= 1;
            match rng.below(100) {
                0..=79 => NoData,
                80..=91 => SidUpdate,
                92..=95 => SidBad,
                _ => SpeechBad,
            }
        } else {
            match rng.below(100) {
                0..=69 => SpeechGood,
                70..=74 => SpeechDegraded,
                75..=79 => SpeechBad,
                80..=81 => Onset,
                82..=84 => NoData,
                85..=89 => SidBad,
                _ => {
                    dtx_left = rng.below(80);
                    SidFirst
                }
            }
        };
        if !mix.dtx && matches!(frame_type, SidFirst | SidUpdate | SidBad | NoData) {
            dtx_left = 0;
            frame_type = SpeechGood;
        }
        if !mix.bad_frames && matches!(frame_type, SpeechBad | SpeechDegraded | Onset) {
            frame_type = SpeechGood;
        }
        let nbits = match frame_type {
            SidFirst | SidUpdate | SidBad => SID_BITS,
            NoData => 0,
            _ => Mode::ALL[mode].bits(),
        };
        let mut bits = [0i16; MAX_SERIAL_SIZE];
        let src = &pool[mode][rng.below(pool[mode].len() as u64) as usize];
        match if mix.random_bits { rng.below(10) } else { 0 } {
            0..=5 => {
                bits[..nbits].copy_from_slice(&src.bits[..nbits]);
                for _ in 0..rng.below(4) {
                    if nbits > 0 {
                        bits[rng.below(nbits as u64) as usize] ^= 1;
                    }
                }
            }
            6..=8 => bits[..nbits]
                .iter_mut()
                .for_each(|b| *b = (rng.u64() >> 40) as i16 & 1),
            _ => bits[..nbits].fill(1),
        }
        let f = Frame {
            frame_type,
            mode: Mode::ALL[mode],
            bits,
        };
        if !is_homing(&f) {
            out.push(f);
        }
    }
    out
}

/// `n` frames of synthetic signals (`Synth`, each held for up to `n / 4` frames) as the encoder
/// sends them: loud, steady and periodic parameters that hold for many frames. One frame in 50
/// is lost.
pub fn encoded(rng: &mut Rng, n: usize) -> Vec<Frame> {
    let mut enc = Encoder::new([Dtx::Off, Dtx::Vad1, Dtx::Vad2][rng.below(3) as usize]);
    let mode = Mode::ALL[rng.below(8) as usize];
    let (mut class, mut left) = (Synth::Dc(0), 0);
    let mut out = Vec::with_capacity(n);
    for k in 0..n {
        if left == 0 {
            left = 1 + rng.below(n as u64 / 4);
            class = Synth::pick(rng, 40);
        }
        left -= 1;
        let pcm = std::array::from_fn(|i| class.at(rng, k * L_FRAME + i));
        let mut f = enc.encode(mode, &pcm);
        if rng.chance(2) {
            f.frame_type = RxFrameType::SpeechBad;
        }
        if !is_homing(&f) {
            out.push(f);
        }
    }
    out
}
