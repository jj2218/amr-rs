//! Gain decoding (`dec_gain2_amr_wb.cpp`): pitch gain and MA-predicted code gain, with the
//! frame-erasure concealment.

use crate::basic_op::*;
use crate::excitation::median5;
use crate::tables::*;

const MEAN_ENER: i16 = 30;

/// Gain decoder memory (`dec_gain[23]` in the C). The histories run oldest first.
#[derive(Clone)]
pub(crate) struct GainMem {
    /// Past quantised energies, newest first.
    past_qua_en: [i16; 4],
    /// The last good frame's code gain.
    prev_gc: i16,
    pbuf: [i16; 5],
    gbuf: [i16; 5],
    /// The good frames' pitch gains (`lagconceal`).
    pub(crate) pbuf2: [i16; 5],
}

impl GainMem {
    /// `dec_gain2_amr_wb_init`.
    pub(crate) fn new() -> Self {
        Self {
            past_qua_en: [-14336; 4],
            prev_gc: 0,
            pbuf: [0; 5],
            gbuf: [0; 5],
            pbuf2: [0; 5],
        }
    }
}

/// Appends `v` to a history, dropping its oldest value.
fn push(buf: &mut [i16; 5], v: i16) {
    buf.copy_within(1.., 0);
    buf[4] = v;
}

/// `dec_gain2_amr_wb`: (gain_pit Q14, gain_cod Q16) for one subframe.
#[allow(clippy::too_many_arguments)] // the C's signature
pub(crate) fn dec_gain2_amr_wb(
    index: i16,
    nbits: i16,
    code: &[i16],
    bfi: bool,
    prev_bfi: bool,
    state: i16,
    unusable_frame: bool,
    vad_hist: i16,
    mem: &mut GainMem,
) -> (i16, i32) {
    let mut exp = 0i16;
    let mut l = dot_product12(code, code, &mut exp);
    exp = exp.wrapping_sub(24);
    one_ov_sqrt_norm(&mut l, &mut exp);
    let gcode_inov = extract_h(shl_int32(l, exp.wrapping_sub(3)));
    let st = state as usize;

    if bfi {
        let (pdown, cdown) = if unusable_frame {
            (PDOWN_UNUSABLE[st], CDOWN_UNUSABLE[st])
        } else {
            (PDOWN_USABLE[st], CDOWN_USABLE[st])
        };
        let past_gain_pit = median5(&mem.pbuf).min(15565);
        let mut past_gain_code = median5(&mem.gbuf);
        if vad_hist <= 2 {
            past_gain_code = mult_int16(cdown, past_gain_code);
        }
        // the mean of the past energies, -3 dB, as TS 26.173 (opencore: sum / 8, and its
        // pipelined copy keeps q[3] instead of shifting it)
        let q = &mut mem.past_qua_en;
        let sum: i32 = q.iter().map(|&v| v as i32).sum();
        q.copy_within(0..3, 1);
        q[0] = ((sum >> 2) as i16).wrapping_sub(3072).max(-14336);
        push(&mut mem.gbuf, past_gain_code);
        push(&mut mem.pbuf, past_gain_pit);
        return (
            mult_int16(pdown, past_gain_pit),
            mul_16by16_to_int32(past_gain_code, gcode_inov),
        );
    }

    let mut l = shl_int32(l_deposit_h(MEAN_ENER), 8);
    for k in 0..4 {
        l = mac_16by16_to_int32(l, PRED[k], mem.past_qua_en[k]);
    }
    let gcode0 = extract_h(l);
    let l = (gcode0 as i32 * 5443) >> 7;
    let (exp_gcode0, frac) = int32_to_dpf(l);
    let gcode0 = power_of_2(14, frac) as i16;
    let exp_gcode0 = exp_gcode0.wrapping_sub(14);
    let p = if nbits == 6 {
        &T_QUA_GAIN6B[..]
    } else {
        &T_QUA_GAIN7B[..]
    };
    let gain_pit = p[(index as usize) << 1];
    let g_code = p[((index as usize) << 1) + 1];
    let mut gain_cod = shl_int32(
        mul_16by16_to_int32(g_code, gcode0),
        exp_gcode0.wrapping_add(4),
    );
    if prev_bfi {
        let l = mul_16by16_to_int32(mem.prev_gc, 5120);
        if gain_cod > l && gain_cod > 6_553_600 {
            gain_cod = l;
        }
    }
    mem.prev_gc = amr_wb_round(shl_int32(gain_cod, 3));
    push(&mut mem.gbuf, mem.prev_gc);
    push(&mut mem.pbuf, gain_pit);
    push(&mut mem.pbuf2, gain_pit);
    let (hi, lo) = int32_to_dpf(gain_cod);
    let gain_cod = shl_int32(mpy_dpf_32_16_wrapping(hi, lo, gcode_inov), 3);
    let (mut e, mut f) = (0i16, 0i16);
    amrwb_log_2(g_code as i32, &mut e, &mut f);
    let e = e.wrapping_sub(11);
    mem.past_qua_en.copy_within(0..3, 1);
    mem.past_qua_en[0] = (mpy_dpf_32_16_wrapping(e, f, 24660) >> 3) as i16;
    (gain_pit, gain_cod)
}
