//! `preemphasis` (opencore `dec/src/preemph.cpp`).

use super::L_FRAME;
use crate::basic_op::{mult, sub};

/// `preemphasisState`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PreemphasisState {
    pub(crate) mem_pre: i16,
}

/// `preemphasis`: in-place filter `signal[i] -= g * signal[i - 1]` over `l` samples, with
/// `signal[-1]` taken from (and the last input sample saved to) `st.mem_pre`; `l` in 1..=L_FRAME.
pub(crate) fn preemphasis(st: &mut PreemphasisState, signal: &mut [i16], g: i16, l: usize) {
    // The C runs backwards, so every output reads the unmodified x[i - 1]: independent
    // lanes.
    let x = &mut signal[..l];
    debug_assert!((1..=L_FRAME).contains(&l));
    let mut prev = [0i16; L_FRAME];
    prev[0] = st.mem_pre;
    prev[1..l].copy_from_slice(&x[..l - 1]);
    st.mem_pre = x[l - 1];
    for (o, &p) in x.iter_mut().zip(&prev[..l]) {
        *o = sub(*o, mult(g, p));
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

    // The TS 26.073 reference, in the shape of the opencore functions these tests were
    // written against (`ov`/`o`: its overflow flag; table arguments unused).
    use ref26073_sys::{ref_preemphasis, ref_preemphasis_reset};
    unsafe fn c_preemphasis(st: *mut CState, sig: *mut i16, g: i16, l: i16, ov: *mut i32) {
        unsafe { ref26073_sys::with_ref(ov, || ref_preemphasis(st.cast(), sig, g, l)) };
    }
    unsafe fn preemphasis_reset(st: *mut CState) -> i16 {
        (unsafe {
            ref26073_sys::with_ref(std::ptr::null_mut(), || ref_preemphasis_reset(st.cast()))
        }) as i16
    }

    #[test]
    fn post_preemphasis_vs_ref() {
        let mut g = Rng::new(10);
        let (mut mult_sat, mut sub_sat) = (0u32, 0u32);
        for seq in 0..20 {
            let mut st = PreemphasisState { mem_pre: g.i16() };
            let mut cst = CState(st.mem_pre);
            if seq % 2 == 0 {
                st = Default::default();
                assert_eq!(unsafe { preemphasis_reset(&mut cst) }, 0);
                assert_eq!(st.mem_pre, cst.0);
            }
            let gain = g.i16();
            for call in 0..1000 {
                let l = [40usize, 40, 160, 1, 2, 7][call % 6];
                let mut sig = [0i16; 160];
                signal(&mut g, &mut sig);
                let mut gg = if call % 4 == 0 { g.i16() } else { gain };
                if call % 5 == 0 {
                    // mult's only saturation, (-32768)^2, then sub's (x - 32767 < -32768)
                    gg = i16::MIN;
                    for v in &mut sig[..l] {
                        if g.u64().is_multiple_of(3) {
                            *v = i16::MIN;
                        }
                    }
                }
                // observed saturations of each operator (the scalar reference ops)
                for i in 0..l {
                    let prev = if i == 0 { st.mem_pre } else { sig[i - 1] };
                    let p = mult(gg, prev);
                    mult_sat += (gg == i16::MIN && prev == i16::MIN) as u32;
                    sub_sat += sig[i].checked_sub(p).is_none() as u32;
                }
                let mut csig = sig;
                let mut cov = 0;
                preemphasis(&mut st, &mut sig, gg, l);
                unsafe { c_preemphasis(&mut cst, csig.as_mut_ptr(), gg, l as i16, &mut cov) };
                assert_eq!((sig, st.mem_pre), (csig, cst.0), "seq {seq} call {call}");
            }
        }
        assert!(
            mult_sat > 100 && sub_sat > 100,
            "classes: {mult_sat} {sub_sat}"
        );
    }
}
