//! `agc`, `agc2` and their energy helpers (opencore `dec/src/agc.cpp`), with TS 26.073's
//! saturating basic operators throughout (opencore's plain C arithmetic in `agc` wraps and
//! truncates).

use crate::basic_op::{
    MAX_16, MAX_32, add, div_s, energy, l_mult, l_shl, l_shr, mult, norm_l, round, sub,
};
use crate::cnst::L_FRAME;
use crate::math::inv_sqrt;

/// `agcState`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AgcState {
    pub(crate) past_gain: i16,
}

impl Default for AgcState {
    fn default() -> Self {
        Self { past_gain: 4096 }
    }
}

/// `energy_old` (static in C): energy of `in_[..l_trm] >> 2`.
fn energy_old(in_: &[i16], l_trm: usize) -> i32 {
    let mut t = [0i16; L_FRAME];
    for (t, &v) in t.iter_mut().zip(&in_[..l_trm]) {
        *t = v >> 2;
    }
    energy(0, &t[..l_trm])
}

/// `energy_new` (static in C): energy of `in_[..l_trm]` scaled by 1/16, falling back to
/// `energy_old` if the sum saturates.
fn energy_new(in_: &[i16], l_trm: usize) -> i32 {
    let s = energy(0, &in_[..l_trm]);
    if s != MAX_32 {
        s >> 4
    } else {
        energy_old(in_, l_trm)
    }
}

/// The gain that takes `sig_out` to the energy of `sig_in`; `None`: `sig_out` is silent.
fn energy_gain(sig_in: &[i16], sig_out: &[i16], l_trm: usize) -> Option<i16> {
    let s = energy_new(sig_out, l_trm);
    if s == 0 {
        return None;
    }
    let exp = norm_l(s) - 1;
    let gain_out = round(l_shl(s, exp));
    let s = energy_new(sig_in, l_trm);
    if s == 0 {
        return Some(0);
    }
    let i = norm_l(s);
    let gain_in = round(l_shl(s, i));
    let s = l_shl(div_s(gain_out, gain_in) as i32, 7);
    Some(round(l_shl(inv_sqrt(l_shr(s, exp - i)), 9)))
}

/// `agc`: scales `sig_out[..l_trm]` to the energy of `sig_in[..l_trm]`, smoothing the gain with
/// `agc_fac` across calls.
pub(crate) fn agc(
    st: &mut AgcState,
    sig_in: &[i16],
    sig_out: &mut [i16],
    agc_fac: i16,
    l_trm: usize,
) {
    let Some(g) = energy_gain(sig_in, sig_out, l_trm) else {
        st.past_gain = 0;
        return;
    };
    let g0 = mult(g, sub(32767, agc_fac));

    let mut gain = st.past_gain;
    if agc_fac >= 0 && g0 >= 0 {
        // Every new gain is in -32767..=32767 (gain fac >> 15 >= -32767 for fac <= 32767): `mult`
        // can't saturate and `add` only upwards, a min (flagged). The serial recursion alone,
        // then the scaling as lanes: `l_mult` can't saturate (gain > -32768), `L_shl(.., 3)`
        // clamps 16 v gain, i.e. v gain at +-2^27, then `>> 16`.
        let mut gains = [0i16; L_FRAME];
        for g in &mut gains[..l_trm] {
            let s = ((gain as i32 * agc_fac as i32) >> 15) + g0 as i32;
            gain = s.min(MAX_16 as i32) as i16;
            *g = gain;
        }
        for (v, &g) in sig_out[..l_trm].iter_mut().zip(&gains) {
            let p = *v as i32 * g as i32;
            *v = (p.clamp(-(1 << 27), (1 << 27) - 1) >> 12) as i16;
        }
    } else {
        for v in &mut sig_out[..l_trm] {
            gain = mult(gain, agc_fac);
            gain = add(gain, g0);
            *v = (l_shl(l_mult(*v, gain), 3) >> 16) as i16;
        }
    }
    st.past_gain = gain;
}

/// `agc2`: like `agc` but without smoothing or state (gain applied directly, saturating).
pub(crate) fn agc2(sig_in: &[i16], sig_out: &mut [i16], l_trm: usize) {
    if let Some(g) = energy_gain(sig_in, sig_out, l_trm) {
        for v in &mut sig_out[..l_trm] {
            *v = (l_shl(l_mult(*v, g), 3) >> 16) as i16;
        }
    }
}

#[cfg(all(test, oracle))]
#[allow(unsafe_code, clippy::undocumented_unsafe_blocks)]
mod vs_ref {
    use super::*;
    use crate::testutil::Rng;
    use crate::testutil::signal;

    /// `#[repr(C)]` mirror of the C state struct (one `Word16`).
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct CState(i16);

    // agc, agc2, agc_reset against the TS 26.073 reference (values and state: its flag is
    // global); the energy helpers (static there) against opencore.
    use opencore_sys::{energy_new_Wrapper, energy_old_Wrapper};
    use ref26073_sys::{ref_agc as c_agc, ref_agc_reset as agc_reset, ref_agc2 as c_agc2};

    /// Signal pairs: random, all-zero (the `s == 0` branches) and full-scale (energy saturation).
    fn sig(g: &mut Rng, buf: &mut [i16]) {
        match g.u64() % 10 {
            0 => buf.fill(0),
            1 => buf
                .iter_mut()
                .for_each(|v| *v = [i16::MIN, i16::MAX][(g.u64() & 1) as usize]),
            _ => signal(g, buf),
        }
    }

    const LENS: [usize; 5] = [40, 40, 160, 1, 13];

    #[test]
    fn post_energy_vs_ref() {
        let mut g = Rng::new(20);
        for case in 0..50_000 {
            let l = LENS[case % LENS.len()];
            let mut x = [0i16; 160];
            sig(&mut g, &mut x);
            for new in [false, true] {
                let ov = g.u64() & 1 == 0;
                let mut cov = ov as i32;
                let (r, c) = if new {
                    (energy_new(&x, l), unsafe {
                        energy_new_Wrapper(x.as_mut_ptr(), l as i16, &mut cov)
                    })
                } else {
                    (energy_old(&x, l), unsafe {
                        energy_old_Wrapper(x.as_mut_ptr(), l as i16, &mut cov)
                    })
                };
                assert_eq!((r), (c), "case {case} new={new}");
            }
        }
    }

    #[test]
    fn post_agc_vs_ref() {
        let mut g = Rng::new(21);
        for seq in 0..20 {
            let mut st = AgcState { past_gain: g.i16() };
            let mut cst = CState(st.past_gain);
            if seq % 2 == 0 {
                st = Default::default();
                assert_eq!(unsafe { agc_reset((&raw mut cst).cast()) }, 0);
                assert_eq!(st.past_gain, cst.0);
            }
            for call in 0..1000 {
                let l = LENS[call % LENS.len()];
                let fac = if seq % 3 == 0 { g.i16() } else { 29491 };
                let (mut i, mut o) = ([0i16; 160], [0i16; 160]);
                sig(&mut g, &mut i);
                sig(&mut g, &mut o);
                let (mut ci, mut co) = (i, o);
                agc(&mut st, &i, &mut o, fac, l);
                {
                    unsafe {
                        c_agc(
                            (&raw mut cst).cast(),
                            ci.as_mut_ptr(),
                            co.as_mut_ptr(),
                            fac,
                            l as i16,
                        )
                    };
                }
                assert_eq!((o, st.past_gain), (co, cst.0), "seq {seq} call {call}");
                assert_eq!(i, ci);
            }
        }
    }

    #[test]
    fn post_agc2_vs_ref() {
        let mut g = Rng::new(22);
        for case in 0..50_000 {
            let l = LENS[case % LENS.len()];
            let (mut i, mut o) = ([0i16; 160], [0i16; 160]);
            sig(&mut g, &mut i);
            sig(&mut g, &mut o);
            let (mut ci, mut co) = (i, o);
            agc2(&i, &mut o, l);
            {
                unsafe { c_agc2(ci.as_mut_ptr(), co.as_mut_ptr(), l as i16) };
            }
            assert_eq!(o, co, "case {case}");
        }
    }
}
