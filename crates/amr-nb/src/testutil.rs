//! Shared helpers for differential tests against the C oracle.

/// Deterministic xorshift64* generator: reproducible inputs without extra dependencies.
pub struct Rng(pub u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn u64(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Mostly uniform i16, with a bias towards edge values (0, ±1, extremes, powers of two).
    pub fn i16(&mut self) -> i16 {
        match self.u64() % 8 {
            0 => [0, 1, -1, i16::MAX, i16::MIN, 0x4000, -0x4000, 0x7ffe][(self.u64() % 8) as usize],
            1 => (1i16 << (self.u64() % 15)).wrapping_mul(if self.u64() & 1 == 0 { 1 } else { -1 }),
            _ => self.u64() as i16,
        }
    }
    pub fn i32(&mut self) -> i32 {
        match self.u64() % 8 {
            0 => [
                0,
                1,
                -1,
                i32::MAX,
                i32::MIN,
                0x4000_0000,
                -0x4000_0000,
                0x7fff_ffff - 1,
            ][(self.u64() % 8) as usize],
            1 => (1i32 << (self.u64() % 31)).wrapping_mul(if self.u64() & 1 == 0 { 1 } else { -1 }),
            _ => self.u64() as i32,
        }
    }
    /// Small shift amount in -40..=40 (covers saturation and out-of-range branches).
    pub fn shift(&mut self) -> i16 {
        (self.u64() % 81) as i16 - 40
    }
    /// Uniform-ish in `0..n` (`n > 0`).
    #[allow(dead_code)] // the integration tests' (`#[path]`)
    pub fn below(&mut self, n: u64) -> u64 {
        self.u64() % n
    }
    /// True `percent` times in 100.
    #[allow(dead_code)] // the integration tests' (`#[path]`)
    pub fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
}

/// Number of random cases per differential test.
pub const N: usize = cases(200_000);

/// Fills `buf` with a signal of random amplitude (`>> 0..16`), sprinkled (1 in 16) with
/// full-range values.
pub fn signal(g: &mut Rng, buf: &mut [i16]) {
    let scale = (g.u64() % 16) as u32;
    for v in buf {
        *v = if g.u64().is_multiple_of(16) {
            g.i16()
        } else {
            (g.u64() as i16) >> scale
        };
    }
}

/// The number in environment variable `key` (a longer run by hand), or `default`.
#[allow(dead_code)] // not every test build uses it
pub fn env(key: &str, default: u64) -> u64 {
    std::env::var(key).map_or(default, |v| v.parse().expect("a number"))
}

/// A synthetic signal with its parameters (rate-free: periods in samples, frequencies in cycles
/// per sample): the kinds that reach the saturations and ties the 3GPP vectors, speech and noise
/// miss (RESULTS.md, amr-nb's defects 13-18). The same copy in amr-nb and amr-wb.
#[allow(dead_code)] // not every test build uses it
#[derive(Clone, Debug)]
pub enum Synth {
    /// One sample of the amplitude every `.0` samples; `.2`: the signs alternate.
    Pulses(usize, i16, bool),
    /// A square wave (half-period, its two values).
    Square(usize, i16, i16),
    /// A sawtooth (period, amplitude).
    Saw(usize, i16),
    /// A sum of sines (frequency, amplitude), saturated to 16 bits.
    Tones(Vec<(f64, f64)>),
    /// Random signs of one amplitude.
    Signs(i16),
    /// A constant.
    Dc(i16),
}

#[allow(dead_code)] // not every test build uses it
impl Synth {
    /// A random signal for a codec with subframes of `sub` samples, many at full scale, many
    /// periods within 4 samples of whole subframes (defect 14: half-period 167).
    pub fn pick(g: &mut Rng, sub: usize) -> Self {
        let amp = [32767, 32767, 32767, 30000, 12000, 2000, 200, 4][g.below(8) as usize];
        let period = if g.chance(40) {
            sub * (1 + g.below(6) as usize) + g.below(9) as usize - 4
        } else {
            let longest = if g.chance(50) { 12 } else { 300 };
            1 + g.below(longest) as usize
        };
        match g.below(8) {
            0 | 1 => Self::Pulses(period, amp, g.chance(30)),
            2 => Self::Square(period, amp, if g.chance(50) { -amp } else { !amp }),
            3 => Self::Saw(period + 1, amp),
            4 if g.chance(50) => {
                // steady tones, about one per two poles, over a band from 0: prediction
                // coefficients of 8.0 and more (defect 15)
                let n = sub as u64 / 8 + g.below(3);
                let top = 0.15 + g.below(3000) as f64 / 10_000.0;
                let scale = [1000.0, 4000.0, 12_000.0][g.below(3) as usize];
                Self::Tones(
                    (0..n)
                        .map(|k| {
                            let f = top * (k as f64 + g.below(100) as f64 / 100.0) / n as f64;
                            (f, scale * ((1 + g.below(100)) as f64 / 300.0).sqrt())
                        })
                        .collect(),
                )
            }
            4 => {
                // any steady tones in a band
                let n = 1 + g.below(9);
                let lo = g.below(2500) as f64 / 10_000.0;
                let step = (0.49 - lo) * g.below(1000) as f64 / 1000.0 / n as f64;
                Self::Tones(
                    (0..n)
                        .map(|k| {
                            let f = lo + step * (k as f64 + g.below(100) as f64 / 200.0);
                            (f, amp as f64 / n as f64 * (1 + g.below(4)) as f64 / 3.0)
                        })
                        .collect(),
                )
            }
            5 => {
                // harmonics with an empty band (defect 16: 50 to 100 Hz of 8 kHz, 0.13 to 0.38)
                let f0 = (40 + g.below(400)) as f64 / 16_000.0;
                let lo = g.below(4000) as f64 / 10_000.0;
                let hi = lo + g.below(2500) as f64 / 10_000.0;
                let amp = if g.chance(50) { 14_400 } else { amp };
                Self::Tones(
                    (1..100)
                        .map(|k| k as f64 * f0)
                        .filter(|&f| f < 0.49 && (f < lo || f > hi))
                        .map(|f| (f, amp as f64 / 12.0))
                        .collect(),
                )
            }
            6 => Self::Signs(amp),
            _ => Self::Dc(if g.chance(50) { amp } else { !amp }),
        }
    }

    /// Sample `n`.
    pub fn at(&self, g: &mut Rng, n: usize) -> i16 {
        match *self {
            Self::Pulses(period, amp, alt) => match (n % period, alt && (n / period) % 2 == 1) {
                (0, false) => amp,
                (0, true) => -amp,
                _ => 0,
            },
            Self::Square(half, high, low) => {
                if (n / half).is_multiple_of(2) {
                    high
                } else {
                    low
                }
            }
            Self::Saw(period, amp) => {
                let a = amp as i64;
                (2 * a * (n % period) as i64 / (period as i64 - 1) - a) as i16
            }
            Self::Tones(ref t) => {
                let w = std::f64::consts::TAU * n as f64;
                t.iter().map(|&(f, a)| a * (w * f).sin()).sum::<f64>() as i16
            }
            Self::Signs(amp) => {
                if g.u64() >> 63 == 0 {
                    amp
                } else {
                    !amp
                }
            }
            Self::Dc(v) => v,
        }
    }
}

/// `n` random cases per test, or `n / 1000` (at least 16) under Miri (`just miri`), which
/// interprets every instruction.
#[allow(dead_code)] // not every test build uses it
pub const fn cases(n: usize) -> usize {
    if cfg!(miri) {
        if n / 1000 > 16 { n / 1000 } else { 16 }
    } else {
        n
    }
}
