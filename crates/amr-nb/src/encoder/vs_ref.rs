//! The encoder's differential tests against the TS 26.073 reference (`ref26073-sys`): the whole
//! encoder and `Pre_Process`, and the helpers each module's own `vs_ref` shares (signals, impulse
//! responses, opencore's tables, the reference in opencore's function shapes: `refc`). opencore
//! where a test says so, and as `kern`'s speed baseline.
#![allow(unsafe_code, clippy::undocumented_unsafe_blocks)]

use crate::cnst::{CodecMode, L_FRAME};
use crate::testutil::{N, Rng, Synth};
use std::ffi::c_void;

pub(crate) type CFlag = i32;

pub(crate) use crate::testutil::signal;

pub(crate) fn mode_of(g: &mut Rng) -> CodecMode {
    CodecMode::ALL[(g.u64() % 8) as usize]
}

/// The TS 26.073 reference (`ref26073-sys`) behind the opencore-shaped signatures these tests
/// were written against: the tables argument is unused, the reference's global overflow flag is
/// ORed into `o` ([`with_ref`]: sticky, as opencore's). Each call holds the reference lock.
#[allow(clippy::too_many_arguments)]
pub(crate) mod refc {
    use super::CFlag;
    pub(crate) use ref26073_sys::with_ref;

    pub(crate) use ref26073_sys::{ref_Pre_Process, ref_cbsearch, ref_cor_h};

    /// `Pre_Process` (its state: 6 Word16s, as `Pre_ProcessState`).
    pub(crate) unsafe fn c_pre_process<S>(st: *mut S, signal: *mut i16, lg: i16) {
        unsafe {
            with_ref(std::ptr::null_mut(), || {
                ref_Pre_Process(st.cast(), signal, lg)
            })
        };
    }
    pub(crate) unsafe fn c_cor_h(h: *mut i16, sign: *mut i16, rr: *mut [i16; 40], o: *mut CFlag) {
        unsafe { with_ref(o, || ref_cor_h(h, sign, rr)) }
    }
    pub(crate) unsafe fn c_cbsearch(
        x: *mut i16,
        h: *mut i16,
        t0: i16,
        sharp: i16,
        gain_pit: i16,
        res2: *mut i16,
        code: *mut i16,
        y: *mut i16,
        anap: *mut *mut i16,
        mode: i32,
        sub_nr: i16,
        o: *mut CFlag,
    ) {
        unsafe {
            with_ref(o, || {
                ref_cbsearch(x, h, t0, sharp, gain_pit, res2, code, y, anap, mode, sub_nr);
            })
        }
    }
}

/// Whole-encoder differential: Rust `Encoder` vs the TS 26.073 reference encoder
/// (`Speech_Encode_Frame` + `sid_sync`, as its `coder.c` drives them) on synthetic signals that
/// reach the saturation and DTX paths the 3GPP vectors don't. (opencore wraps on many of them.)
pub(crate) mod whole {
    use super::*;
    use crate::cnst::{L_FRAME, L_SUBFR};
    use crate::encoder::{Dtx, Encoder};

    /// Signal generator: per segment a random mix of tone, noise, silence and clipping.
    pub(crate) struct Gen {
        pub(crate) g: Rng,
        pub(crate) phase: f64,
        pub(crate) freq: f64,
        pub(crate) amp: f64,
        pub(crate) noise: i32,
        pub(crate) clip: bool,
        pub(crate) left: usize,
    }

    impl Gen {
        pub(crate) fn new(seed: u64) -> Self {
            Self {
                g: Rng::new(seed),
                phase: 0.0,
                freq: 0.0,
                amp: 0.0,
                noise: 0,
                clip: false,
                left: 0,
            }
        }
        pub(crate) fn frame(&mut self) -> [i16; L_FRAME] {
            if self.left == 0 {
                let g = &mut self.g;
                self.left = 1 + (g.u64() % 40) as usize;
                self.freq = (g.u64() % 3800) as f64 / 8000.0;
                self.amp = [0.0, 30.0, 500.0, 8000.0, 40000.0][(g.u64() % 5) as usize];
                self.noise = [0, 4, 200, 3000, 32767][(g.u64() % 5) as usize];
                self.clip = g.u64().is_multiple_of(8);
            }
            self.left -= 1;
            std::array::from_fn(|_| {
                self.phase += self.freq * std::f64::consts::TAU;
                let n = if self.noise > 0 {
                    (self.g.u64() % (2 * self.noise as u64 + 1)) as i32 - self.noise
                } else {
                    0
                };
                let v = (self.amp * self.phase.sin()) as i32 + n;
                let v = if self.clip { v.signum() * 32767 } else { v };
                v.clamp(-32768, 32767) as i16
            })
        }
    }

    pub(crate) fn run(seed: u64, dtx: Dtx, frames: usize) {
        let mut sig = Gen::new(seed);
        let mut g = Rng::new(seed ^ 0xabcdef);
        let mut mode = mode_of(&mut g);
        let next = |_| {
            if g.u64().is_multiple_of(16) {
                mode = mode_of(&mut g);
            }
            (mode, sig.frame())
        };
        if let Err(e) = compare(dtx, frames, next) {
            panic!("seed {seed} {e}");
        }
    }

    /// `frames` frames of `next` (the frame's index → its mode and samples) through both
    /// encoders; the first difference.
    fn compare(
        dtx: Dtx,
        frames: usize,
        mut next: impl FnMut(usize) -> (CodecMode, [i16; L_FRAME]),
    ) -> Result<(), String> {
        let mut rust = Encoder::new(dtx);
        let mut c = ref26073_sys::Encoder::new(match dtx {
            Dtx::Off => ref26073_sys::Dtx::Off,
            Dtx::Vad1 => ref26073_sys::Dtx::Vad1,
            Dtx::Vad2 => ref26073_sys::Dtx::Vad2,
        });
        for f in 0..frames {
            let (mode, pcm) = next(f);
            assert!(
                pcm.iter().any(|&s| s != 0x0008),
                "a homing frame: coder.c would reset"
            );
            let (c_tx, c_bits) = c.encode(mode as i32, &pcm);
            let r = rust.encode(crate::Mode::ALL[mode as usize], &pcm);
            let tx = match r.frame_type {
                crate::RxFrameType::SpeechGood => 0,
                crate::RxFrameType::SidFirst => 1,
                crate::RxFrameType::SidUpdate => 2,
                _ => 3,
            };
            if (tx, r.bits) != (c_tx, c_bits) {
                return Err(format!(
                    "{dtx:?} frame {f} {mode:?}: tx type {tx}, C {c_tx}"
                ));
            }
        }
        Ok(())
    }

    /// Synthetic signals (`Synth`) held for 10 to 60 frames, mostly at one mode, a quarter of
    /// them with noise added, silence between some: DTX off and with either VAD.
    /// `NB_STRESS_STREAMS=<n>`: the streams per DTX setting (default 40, of `NB_STRESS_FRAMES`
    /// frames), from seed `NB_STRESS_SEED`.
    #[test]
    fn encoder_matches_ref_on_synthetic_signals() {
        use crate::testutil::env;
        let (first, frames) = (env("NB_STRESS_SEED", 1000), env("NB_STRESS_FRAMES", 300));
        let mut failing = Vec::new();
        for seed in first..first + env("NB_STRESS_STREAMS", 40) {
            for dtx in [Dtx::Off, Dtx::Vad1, Dtx::Vad2] {
                let mut g = Rng::new(seed);
                let (mut class, mut left, mut noise) = (Synth::Dc(0), 0, 0);
                let (mut mode, mut log) = (CodecMode::MR475, String::new());
                let r = compare(dtx, frames as usize, |f| {
                    if left == 0 {
                        left = 10 + g.below(frames / 6);
                        mode = mode_of(&mut g);
                        class = if g.chance(10) {
                            Synth::Dc(0)
                        } else {
                            Synth::pick(&mut g, L_SUBFR)
                        };
                        noise = if g.chance(25) { 1 << g.below(12) } else { 0 };
                        log = format!("from {f}: {class:?} + {noise}");
                    }
                    left -= 1;
                    if g.chance(1) {
                        mode = mode_of(&mut g);
                    }
                    let pcm = std::array::from_fn(|i| {
                        let v = class.at(&mut g, f * L_FRAME + i);
                        let n = g.below(2 * noise + 1) as i32 - noise as i32;
                        (v as i32 + n).clamp(-32768, 32767) as i16
                    });
                    (mode, pcm)
                });
                if let Err(e) = r {
                    failing.push(format!("seed {seed} {e}; {log}"));
                }
            }
        }
        assert!(failing.is_empty(), "{failing:#?}");
    }

    /// One synthetic signal from a fresh encoder, 40 frames at one mode: steady sounds change the
    /// output in their first frames or never (defects 14-16). `NB_STRESS_STARTS=<n>`: the
    /// signals (default 100), from seed `NB_STRESS_SEED`.
    #[test]
    fn encoder_matches_ref_from_a_fresh_start() {
        use crate::testutil::env;
        let first = env("NB_STRESS_SEED", 1000);
        let mut failing = Vec::new();
        for seed in first..first + env("NB_STRESS_STARTS", 100) {
            let mut g = Rng::new(seed);
            let (mode, class) = (mode_of(&mut g), Synth::pick(&mut g, L_SUBFR));
            let r = compare(Dtx::Off, 40, |f| {
                let pcm = std::array::from_fn(|i| class.at(&mut g, f * L_FRAME + i));
                (mode, pcm)
            });
            if let Err(e) = r {
                failing.push(format!("seed {seed} {e}; {class:?}"));
            }
        }
        assert!(failing.is_empty(), "{} {failing:#?}", failing.len());
    }

    /// Every speech mode from a fresh encoder on `frames` frames of `x(n)` (n: the sample's index).
    fn run_signal(name: &str, frames: usize, x: impl Fn(usize) -> i16) {
        for &mode in &CodecMode::ALL[..8] {
            let mut rust = Encoder::new(Dtx::Off);
            let mut c = ref26073_sys::Encoder::new(ref26073_sys::Dtx::Off);
            for f in 0..frames {
                let pcm: [i16; L_FRAME] = std::array::from_fn(|i| x(f * L_FRAME + i));
                let (_, c_bits) = c.encode(mode as i32, &pcm);
                let r = rust.encode(crate::Mode::ALL[mode as usize], &pcm);
                assert_eq!(r.bits, c_bits, "{name} frame {f} {mode:?}");
            }
        }
    }

    /// A sum of sines (Hz, amplitude), saturated to 16 bits.
    fn tones(n: usize, t: &[(f64, f64)]) -> i16 {
        let w = std::f64::consts::TAU * n as f64 / 8000.0;
        t.iter().map(|&(hz, a)| a * (w * hz).sin()).sum::<f64>() as i16
    }

    /// Full-scale square waves (half-periods around 4 subframes): MR475's joint gain search meets
    /// a target energy of 32767, where the C's `add(en, 3)` saturates (half-period 167 did).
    #[test]
    pub(crate) fn encoder_matches_ref_on_full_scale_squares() {
        for half in 163..=170 {
            run_signal(&format!("square {half}"), 40, |n| {
                if (n / half).is_multiple_of(2) {
                    32767
                } else {
                    -32767
                }
            });
        }
    }

    /// Five steady tones: prediction coefficients of 8.0 and more, which `levinson`'s
    /// `round(L_shl())` saturates.
    #[test]
    pub(crate) fn encoder_matches_ref_on_five_tones() {
        let t = [
            (314., 0.26f64),
            (963., 0.251),
            (1560., 0.236),
            (2124., 0.184),
            (2476., 0.0695),
        ];
        for scale in [1000., 4000., 12000.] {
            let t = t.map(|(hz, p)| (hz, scale * p.sqrt()));
            run_signal(&format!("five tones {scale}"), 30, |n| tones(n, &t));
        }
    }

    /// Harmonics in two bands with nothing between them: adjacent LSPs more than 32767 apart,
    /// where `check_lsp`'s `sub` saturates.
    #[test]
    pub(crate) fn encoder_matches_ref_on_a_spectral_gap() {
        for (f0, lo, hi) in [
            (50., 1800., 2000.),
            (100., 1500., 2300.),
            (70., 1200., 2600.),
            (100., 1000., 3000.),
        ] {
            let t: Vec<_> = (1..80)
                .map(|k| k as f64 * f0)
                .filter(|&hz| hz < lo || (hz > hi && hz < 3950.))
                .map(|hz| (hz, 1200.))
                .collect();
            run_signal(&format!("gap {f0} {lo} {hi}"), 40, |n| tones(n, &t));
        }
    }

    #[test]
    pub(crate) fn encoder_matches_ref_without_dtx() {
        for seed in 0..40 {
            run(seed, Dtx::Off, 500);
        }
    }

    #[test]
    pub(crate) fn encoder_matches_ref_with_dtx() {
        for seed in 100..140 {
            run(seed, Dtx::Vad1, 500);
        }
    }

    #[test]
    pub(crate) fn encoder_matches_ref_with_dtx_vad2() {
        for seed in 200..240 {
            run(seed, Dtx::Vad2, 500);
        }
    }
}

pub(crate) use opencore_sys::cbsearch as oc_cbsearch;

#[repr(C)]
pub(crate) struct CommonAmrTbls {
    pub(crate) ptrs: [*const c_void; 34],
}

pub(crate) use opencore_sys::get_const_tbls;

pub(crate) fn tables() -> CommonAmrTbls {
    let mut t = CommonAmrTbls {
        ptrs: [std::ptr::null(); 34],
    };
    unsafe { get_const_tbls((&raw mut t).cast()) };
    t
}

// opencore, for `kernel_timing` (`BENCH=kern`): the speed baseline stays the C we beat.
pub(crate) use opencore_sys::{
    Convolve as oc_convolve, MR795_gain_quant as oc_mr795_gain_quant, cor_h as oc_cor_h,
};

pub(crate) use opencore_sys::{Syn_filt as c_syn_filt, search_10and8i40 as c_search_10and8i40};

/// An impulse response: random, decaying at a random rate, sometimes full scale.
pub(crate) fn impulse(g: &mut Rng, h: &mut [i16]) {
    let scale = (g.u64() % 6) as u32;
    let full = g.u64().is_multiple_of(8);
    for (i, v) in h.iter_mut().enumerate() {
        let shift = if full {
            0
        } else {
            scale + (i as u32 / 6).min(12)
        };
        *v = (g.u64() as i16) >> shift;
    }
}

/// Pulse signs: ±32767 as `set_sign12k2` makes them, sometimes arbitrary.
pub(crate) fn signs(g: &mut Rng, sign: &mut [i16; 40]) {
    let any = g.u64().is_multiple_of(4);
    for s in sign {
        *s = match (any, g.u64() & 1) {
            (true, _) => g.i16(),
            (false, 0) => 32767,
            _ => -32767,
        };
    }
}

/// `Pre_Process` vs the C, from reset and from random states (any `lo`, as the one-word form
/// holds for every integer lo) on full-scale and speech-like input. Classes counted: outputs
/// whose accumulator truncates y1_hi (|l| >= 2^27; the form's sext28).
pub(crate) mod pre_process {
    use super::super::{PreProcessState, pre_process};
    use super::refc::c_pre_process;
    use super::*;

    #[repr(C)]
    #[derive(Debug, PartialEq, Eq)]
    pub(crate) struct CState([i16; 6]);

    fn c_of(s: &PreProcessState) -> CState {
        CState([s.y2_hi, s.y2_lo, s.y1_hi, s.y1_lo, s.x0, s.x1])
    }

    #[test]
    pub(crate) fn pre_process_vs_ref() {
        let mut g = Rng::new(77);
        let mut trunc = 0;
        for seq in 0..N / 50 {
            let mut st = if seq.is_multiple_of(2) {
                PreProcessState::default()
            } else {
                PreProcessState {
                    y2_hi: g.i16(),
                    y2_lo: g.i16(),
                    y1_hi: g.i16(),
                    y1_lo: g.i16(),
                    x0: g.i16(),
                    x1: g.i16(),
                }
            };
            let mut cst = c_of(&st);
            for call in 0..8 {
                // a length-1 first call on a random state: one input pair is kept as is
                let lg = if call == 0 && seq % 4 == 1 {
                    1
                } else {
                    [L_FRAME, L_FRAME, 1, 2, 3, 40][call % 6]
                };
                let mut sig = [0i16; L_FRAME];
                if seq.is_multiple_of(3) {
                    // full-scale square-ish waves drive the filter state to its range
                    let a = if g.u64().is_multiple_of(2) {
                        i16::MAX
                    } else {
                        i16::MIN
                    };
                    let p = 1 + (g.u64() % 40) as usize;
                    for (i, v) in sig.iter_mut().enumerate() {
                        *v = if (i / p).is_multiple_of(2) { a } else { !a };
                    }
                } else {
                    signal(&mut g, &mut sig);
                }
                let mut csig = sig;
                // count truncating accumulators with the C's own two-word recursion
                let mut s2 = st.clone();
                for i in 0..lg {
                    let l = s2.y1_hi as i32 * 7807
                        + ((s2.y1_lo as i32 * 7807) >> 15)
                        + s2.y2_hi as i32 * -3733
                        + ((s2.y2_lo as i32 * -3733) >> 15)
                        + s2.x1 as i32 * 1899
                        + s2.x0 as i32 * -3798
                        + sig[i] as i32 * 1899;
                    trunc += (l >> 12 != (l >> 12) as i16 as i32) as u32;
                    (s2.y2_hi, s2.y2_lo) = (s2.y1_hi, s2.y1_lo);
                    s2.y1_hi = (l >> 12) as i16;
                    s2.y1_lo = l.wrapping_shl(3).wrapping_sub((s2.y1_hi as i32) << 15) as i16;
                    (s2.x1, s2.x0) = (s2.x0, sig[i]);
                }
                pre_process(&mut st, &mut sig[..lg]);
                unsafe { c_pre_process(&mut cst, csig.as_mut_ptr(), lg as i16) };
                assert_eq!((sig, &c_of(&st)), (csig, &cst), "seq {seq} call {call}");
            }
        }
        assert!(trunc > 100, "truncating class: {trunc}");
    }
}
