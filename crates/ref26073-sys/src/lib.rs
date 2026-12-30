//! The 3GPP TS 26.073 AMR-NB reference C code, the unit-test oracle: every symbol it defines is
//! prefixed `ref_` (built with VAD option 1) or `ref2_` (a second copy with option 2: the
//! encoder's entry points only; see build.rs). Every function the tests call is declared
//! here, once, with the reference signature (`Word16 = i16`, `Word32 = i32`, `Flag = i32`,
//! `enum Mode` = `i32`, a state struct = `c_void`: callers `.cast()` their `#[repr(C)]` mirror).
//!
//! The reference keeps its overflow flag in one global (`ref_Overflow`), shared by every
//! thread: hold [`lock`] while calling into it (tests run in parallel).
#![allow(non_upper_case_globals, non_snake_case)]

/// The workbench's `.cache/` (the main checkout's from a git worktree): the downloads.
pub const CACHE_DIR: &str = env!("CACHE_DIR");

use std::ffi::c_void;
use std::sync::{Mutex, MutexGuard};

unsafe extern "C" {
    /// The reference's global overflow flag (`Flag Overflow` in basicop2.c).
    pub static mut ref_Overflow: i32;
}

static LOCK: Mutex<()> = Mutex::new(());

/// Serialises use of the reference code (its global flag); a panicking holder doesn't poison it.
pub fn lock() -> MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Reads the global overflow flag (hold [`lock`]).
pub fn overflow() -> bool {
    // SAFETY: a plain int the C code reads and writes; callers hold `lock`.
    unsafe { ref_Overflow != 0 }
}

/// Clears the global overflow flag (hold [`lock`]).
pub fn clear_overflow() {
    // SAFETY: as `overflow`.
    unsafe { ref_Overflow = 0 }
}

/// Runs `f` (calls into the reference) under [`lock`] with the global flag cleared, then ORs the
/// flag into `*o` unless `o` is null: sticky, as the C's global and the ports' `Flag *` are.
///
/// # Safety
/// `o` is null or valid for reads and writes.
pub unsafe fn with_ref<T>(o: *mut i32, f: impl FnOnce() -> T) -> T {
    let _l = lock();
    clear_overflow();
    let r = f();
    if !o.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *o |= overflow() as i32 };
    }
    r
}

/// Bits of the largest frame (`MAX_SERIAL_SIZE`, MR122).
pub const SERIAL: usize = 244;
/// Samples per frame (`L_FRAME`).
pub const FRAME: usize = 160;
/// `RX_NO_DATA` (`frame.h`): a frame without a mode of its own.
const RX_NO_DATA: i32 = 7;

/// The reference decoder (`Speech_Decode_Frame`) as `decoder.c` drives it: a NO_DATA frame takes
/// the previous frame's mode (the reference never initialises it, `sp_dec.h`: MR475 here, as
/// the Rust decoder). No homing: callers stop at a homing frame. Each call holds [`lock`].
pub struct Decoder {
    st: *mut c_void,
    prev_mode: i32,
}

impl Decoder {
    pub fn new() -> Self {
        let mut st = std::ptr::null_mut();
        let _l = lock();
        // SAFETY: the init writes a freshly allocated state into `st`.
        let e = unsafe { ref_Speech_Decode_Frame_init(&mut st, c"Decoder".as_ptr().cast()) };
        assert!(e == 0 && !st.is_null(), "Speech_Decode_Frame_init: {e}");
        Self { st, prev_mode: 0 }
    }

    /// Decodes one frame of `frame_type` (`enum RXFrameType`) at `mode` (`enum Mode`, 0..=7).
    pub fn decode(
        &mut self,
        frame_type: i32,
        mode: i32,
        bits: &[i16; SERIAL],
        out: &mut [i16; FRAME],
    ) {
        let mode = if frame_type == RX_NO_DATA {
            self.prev_mode
        } else {
            mode
        };
        self.prev_mode = mode;
        let mut serial = *bits;
        let _l = lock();
        // SAFETY: `serial` holds the largest frame's bits, `out` one frame, `st` is live.
        unsafe {
            ref_Speech_Decode_Frame(
                self.st,
                mode,
                serial.as_mut_ptr(),
                frame_type,
                out.as_mut_ptr(),
            )
        };
    }
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _l = lock();
        // SAFETY: `st` came from the init and is freed once.
        unsafe { ref_Speech_Decode_Frame_exit(&mut self.st) };
    }
}

/// Discontinuous transmission of [`Encoder`], with the VAD option of its build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dtx {
    Off,
    Vad1,
    Vad2,
}

/// The reference encoder (`Speech_Encode_Frame` + `sid_sync`) as `coder.c` drives it: the TX
/// frame type beside the bits. No homing: callers stop at a homing frame. Each call holds
/// [`lock`].
pub struct Encoder {
    st: *mut c_void,
    sid: *mut c_void,
    vad2: bool,
}

impl Encoder {
    pub fn new(dtx: Dtx) -> Self {
        let (mut st, mut sid) = (std::ptr::null_mut(), std::ptr::null_mut());
        let vad2 = dtx == Dtx::Vad2;
        let init = if vad2 {
            ref2_Speech_Encode_Frame_init
        } else {
            ref_Speech_Encode_Frame_init
        };
        let _l = lock();
        // SAFETY: each init writes a freshly allocated state.
        let e = unsafe {
            init(
                &mut st,
                i32::from(dtx != Dtx::Off),
                c"encoder".as_ptr().cast(),
            ) | ref_sid_sync_init(&mut sid)
        };
        assert!(
            e == 0 && !st.is_null() && !sid.is_null(),
            "encoder init: {e}"
        );
        Self { st, sid, vad2 }
    }

    /// Encodes one frame at `mode` (`enum Mode`, 0..=7): the TX type (`TX_SPEECH_GOOD` 0,
    /// `TX_SID_FIRST` 1, `TX_SID_UPDATE` 2, `TX_NO_DATA` 3) and the frame's bits.
    pub fn encode(&mut self, mode: i32, speech: &[i16; FRAME]) -> (i32, [i16; SERIAL]) {
        let mut pcm = *speech; // the C overwrites its input
        let mut serial = [0i16; SERIAL];
        let (mut used, mut tx) = (0, 0);
        let encode = if self.vad2 {
            ref2_Speech_Encode_Frame
        } else {
            ref_Speech_Encode_Frame
        };
        let _l = lock();
        // SAFETY: `pcm` holds one frame, `serial` the largest frame's bits, the states are live
        // and `st` came from the same build's init.
        unsafe {
            encode(
                self.st,
                mode,
                pcm.as_mut_ptr(),
                serial.as_mut_ptr(),
                &mut used,
            );
            ref_sid_sync(self.sid, used, &mut tx);
        }
        (tx, serial)
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        let exit = if self.vad2 {
            ref2_Speech_Encode_Frame_exit
        } else {
            ref_Speech_Encode_Frame_exit
        };
        let _l = lock();
        // SAFETY: the states came from the inits (`st` from the same build's) and are freed once.
        unsafe {
            exit(&mut self.st);
            ref_sid_sync_exit(&mut self.sid);
        }
    }
}

unsafe extern "C" {
    // a_refl.c
    pub fn ref_A_Refl(a: *mut i16, refl: *mut i16);

    // agc.c
    pub fn ref_agc(st: *mut c_void, i: *mut i16, o: *mut i16, fac: i16, l: i16) -> i32;
    pub fn ref_agc2(i: *mut i16, o: *mut i16, l: i16);
    pub fn ref_agc_reset(st: *mut c_void) -> i32;

    // autocorr.c
    pub fn ref_Autocorr(x: *mut i16, m: i16, rh: *mut i16, rl: *mut i16, w: *const i16) -> i16;

    // az_lsp.c
    pub fn ref_Az_lsp(a: *mut i16, lsp: *mut i16, old: *mut i16);

    // b_cn_cod.c
    pub fn ref_build_CN_code(seed: *mut i32, cod: *mut i16);
    pub fn ref_build_CN_param(seed: *mut i16, n: i16, sizes: *const i16, parm: *mut i16);
    pub fn ref_pseudonoise(reg: *mut i32, n: i16) -> i16;

    // basicop2.c
    pub fn ref_abs_s(a: i16) -> i16;
    pub fn ref_add(a: i16, b: i16) -> i16;
    pub fn ref_div_s(a: i16, b: i16) -> i16;
    pub fn ref_L_add(a: i32, b: i32) -> i32;
    pub fn ref_L_mac(a: i32, b: i16, c: i16) -> i32;
    pub fn ref_L_msu(a: i32, b: i16, c: i16) -> i32;
    pub fn ref_L_mult(a: i16, b: i16) -> i32;
    pub fn ref_L_negate(a: i32) -> i32;
    pub fn ref_L_shl(a: i32, b: i16) -> i32;
    pub fn ref_L_shr(a: i32, b: i16) -> i32;
    pub fn ref_L_shr_r(a: i32, b: i16) -> i32;
    pub fn ref_L_sub(a: i32, b: i32) -> i32;
    pub fn ref_mult(a: i16, b: i16) -> i16;
    pub fn ref_mult_r(a: i16, b: i16) -> i16;
    pub fn ref_negate(a: i16) -> i16;
    pub fn ref_norm_l(a: i32) -> i16;
    pub fn ref_norm_s(a: i16) -> i16;
    pub fn ref_round(a: i32) -> i16;
    pub fn ref_shl(a: i16, b: i16) -> i16;
    pub fn ref_shr(a: i16, b: i16) -> i16;
    pub fn ref_shr_r(a: i16, b: i16) -> i16;
    pub fn ref_sub(a: i16, b: i16) -> i16;

    // bgnscd.c
    pub fn ref_Bgn_scd(
        st: *mut c_void,
        ltp_gain_hist: *mut i16,
        speech: *mut i16,
        voiced_hangover: *mut i16,
    ) -> i16;
    pub fn ref_Bgn_scd_reset(st: *mut c_void) -> i16;

    // c_g_aver.c
    pub fn ref_Cb_gain_average(
        st: *mut c_void,
        mode: i32,
        gain_code: i16,
        lsp: *mut i16,
        lsp_aver: *mut i16,
        bfi: i16,
        prev_bf: i16,
        pdfi: i16,
        prev_pdf: i16,
        in_bg_noise: i16,
        voiced_hangover: i16,
    ) -> i16;
    pub fn ref_Cb_gain_average_reset(st: *mut c_void) -> i16;

    // calc_en.c
    pub fn ref_calc_filt_energies(
        mode: i32,
        xn: *mut i16,
        xn2: *mut i16,
        y1: *mut i16,
        y2: *mut i16,
        g_coeff: *mut i16,
        frac: *mut i16,
        exp: *mut i16,
        cgf: *mut i16,
        cge: *mut i16,
    );

    // cbsearch.c
    pub fn ref_cbsearch(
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
    ) -> i32;

    // convolve.c
    pub fn ref_Convolve(x: *mut i16, h: *mut i16, y: *mut i16, l: i16);

    // cor_h.c
    pub fn ref_cor_h(h: *mut i16, sign: *mut i16, rr: *mut [i16; 40]);
    pub fn ref_cor_h_x(h: *mut i16, x: *mut i16, dn: *mut i16, sf: i16);
    pub fn ref_cor_h_x2(h: *mut i16, x: *mut i16, dn: *mut i16, sf: i16, nb: i16, step: i16);

    // d1035pf.c
    pub fn ref_dec_10i40_35bits(index: *mut i16, cod: *mut i16);

    // d2_11pf.c
    pub fn ref_decode_2i40_11bits(sign: i16, index: i16, cod: *mut i16);

    // d2_9pf.c
    pub fn ref_decode_2i40_9bits(sub: i16, sign: i16, index: i16, cod: *mut i16);

    // d3_14pf.c
    pub fn ref_decode_3i40_14bits(sign: i16, index: i16, cod: *mut i16);

    // d4_17pf.c
    pub fn ref_decode_4i40_17bits(sign: i16, index: i16, cod: *mut i16);

    // d8_31pf.c
    pub fn ref_dec_8i40_31bits(index: *mut i16, cod: *mut i16);

    // d_gain_c.c
    pub fn ref_d_gain_code(st: *mut c_void, mode: i32, index: i16, code: *mut i16, g: *mut i16);

    // d_gain_p.c
    pub fn ref_d_gain_pitch(mode: i32, index: i16) -> i16;

    // d_plsf.c
    pub fn ref_D_plsf_reset(st: *mut c_void) -> i32;

    // d_plsf_3.c
    pub fn ref_D_plsf_3(st: *mut c_void, mode: i32, bfi: i16, ind: *const i16, q: *mut i16);
    pub fn ref_Init_D_plsf_3(st: *mut c_void, index: i16);

    // d_plsf_5.c
    pub fn ref_D_plsf_5(
        st: *mut c_void,
        bfi: i16,
        indice: *const i16,
        lsp1_q: *mut i16,
        lsp2_q: *mut i16,
    ) -> i32;

    // dec_gain.c
    pub fn ref_Dec_gain(
        st: *mut c_void,
        mode: i32,
        index: i16,
        code: *mut i16,
        even_subfr: i16,
        gain_pit: *mut i16,
        gain_cod: *mut i16,
    );

    // dec_lag3.c
    pub fn ref_Dec_lag3(
        index: i16,
        t0_min: i16,
        t0_max: i16,
        i_subfr: i16,
        t0_prev: i16,
        t0: *mut i16,
        t0_frac: *mut i16,
        flag4: i16,
    );

    // dec_lag6.c
    pub fn ref_Dec_lag6(
        index: i16,
        pit_min: i16,
        pit_max: i16,
        i_subfr: i16,
        t0: *mut i16,
        t0_frac: *mut i16,
    );

    // dtx_dec.c
    pub fn ref_dtx_dec_activity_update(st: *mut c_void, lsf: *mut i16, frame: *mut i16);
    pub fn ref_dtx_dec_reset(st: *mut c_void) -> i32;
    pub fn ref_rx_dtx_handler(st: *mut c_void, frame_type: i32) -> i32;

    // ec_gains.c
    pub fn ref_ec_gain_code(st: *mut c_void, pred: *mut c_void, state: i16, gain: *mut i16);
    pub fn ref_ec_gain_code_reset(st: *mut c_void) -> i32;
    pub fn ref_ec_gain_code_update(st: *mut c_void, bfi: i16, prev_bf: i16, g: *mut i16);
    pub fn ref_ec_gain_pitch(st: *mut c_void, state: i16, g: *mut i16);
    pub fn ref_ec_gain_pitch_reset(st: *mut c_void) -> i32;
    pub fn ref_ec_gain_pitch_update(st: *mut c_void, bfi: i16, prev_bf: i16, g: *mut i16);

    // ex_ctrl.c
    pub fn ref_Ex_ctrl(
        exc: *mut i16,
        exc_energy: i16,
        hist: *mut i16,
        voiced_hangover: i16,
        prev_bfi: i16,
        careful: i16,
    ) -> i16;

    // g_code.c
    pub fn ref_G_code(xn2: *const i16, y2: *const i16) -> i16;

    // g_pitch.c
    pub fn ref_G_pitch(mode: i32, xn: *mut i16, y1: *mut i16, g: *mut i16, l: i16) -> i16;

    // gc_pred.c
    pub fn ref_gc_pred(
        st: *mut c_void,
        mode: i32,
        code: *mut i16,
        exp_gcode0: *mut i16,
        frac_gcode0: *mut i16,
        exp_en: *mut i16,
        frac_en: *mut i16,
    );
    pub fn ref_gc_pred_average_limited(st: *mut c_void, a: *mut i16, b: *mut i16);
    pub fn ref_gc_pred_reset(st: *mut c_void) -> i32;
    pub fn ref_gc_pred_update(st: *mut c_void, qua_ener_mr122: i16, qua_ener: i16);

    // gmed_n.c
    pub fn ref_gmed_n(ind: *mut i16, n: i16) -> i16;

    // int_lpc.c
    pub fn ref_Int_lpc_1and3(o: *const i16, m: *const i16, n: *const i16, az: *mut i16);
    pub fn ref_Int_lpc_1and3_2(o: *const i16, m: *const i16, n: *const i16, az: *mut i16);
    pub fn ref_Int_lpc_1to3(o: *const i16, n: *const i16, az: *mut i16);
    pub fn ref_Int_lpc_1to3_2(o: *const i16, n: *const i16, az: *mut i16);

    // int_lsf.c
    pub fn ref_Int_lsf(o: *const i16, n: *const i16, i_subfr: i16, out: *mut i16);

    // inv_sqrt.c
    pub fn ref_Inv_sqrt(x: i32) -> i32;

    // lag_wind.c
    pub fn ref_Lag_window(m: i16, rh: *mut i16, rl: *mut i16);

    // levinson.c
    pub fn ref_Levinson(
        st: *mut c_void,
        rh: *mut i16,
        rl: *mut i16,
        a: *mut i16,
        rc: *mut i16,
    ) -> i32;

    // lflg_upd.c
    pub fn ref_LTP_flag_update(st: *mut c_void, mode: i16);

    // log2.c
    pub fn ref_Log2(x: i32, e: *mut i16, f: *mut i16);
    pub fn ref_Log2_norm(x: i32, exp: i16, e: *mut i16, f: *mut i16);

    // lsp_avg.c
    pub fn ref_lsp_avg(st: *mut c_void, lsp: *const i16);
    pub fn ref_lsp_avg_reset(st: *mut c_void) -> i32;

    // lsp_az.c
    pub fn ref_Lsp_Az(lsp: *const i16, a: *mut i16);

    // lsp_lsf.c
    pub fn ref_Lsf_lsp(lsf: *const i16, lsp: *mut i16, m: i16);
    pub fn ref_Lsf_wt(lsf: *mut i16, wf: *mut i16);
    pub fn ref_Lsp_lsf(lsp: *const i16, lsf: *mut i16, m: i16);

    // mac_32.c
    pub fn ref_Mac_32(x: i32, a: i16, b: i16, c: i16, d: i16) -> i32;
    pub fn ref_Mac_32_16(x: i32, a: i16, b: i16, c: i16) -> i32;

    // oper_32b.c
    pub fn ref_L_Comp(hi: i16, lo: i16) -> i32;
    pub fn ref_L_Extract(a: i32, hi: *mut i16, lo: *mut i16);
    pub fn ref_Mpy_32(a: i16, b: i16, c: i16, d: i16) -> i32;
    pub fn ref_Mpy_32_16(a: i16, b: i16, c: i16) -> i32;

    // ph_disp.c
    pub fn ref_ph_disp(
        s: *mut c_void,
        mode: i32,
        x: *mut i16,
        cb_gain: i16,
        ltp_gain: i16,
        inno: *mut i16,
        pitch_fac: i16,
        tmp_shift: i16,
    );
    pub fn ref_ph_disp_lock(s: *mut c_void);
    pub fn ref_ph_disp_release(s: *mut c_void);
    pub fn ref_ph_disp_reset(s: *mut c_void) -> i32;

    // pitch_fr.c
    pub fn ref_Pitch_fr(
        st: *mut i16,
        mode: i32,
        t_op: *mut i16,
        exc: *mut i16,
        xn: *mut i16,
        h: *mut i16,
        l_subfr: i16,
        i_subfr: i16,
        frac: *mut i16,
        resu3: *mut i16,
        idx: *mut i16,
    ) -> i16;

    // pitch_ol.c
    pub fn ref_Pitch_ol(
        vad: *mut c_void,
        mode: i32,
        sig: *mut i16,
        pit_min: i16,
        pit_max: i16,
        l_frame: i16,
        idx: i16,
        dtx: i32,
    ) -> i16;

    // post_pro.c
    pub fn ref_Post_Process(st: *mut c_void, sig: *mut i16, lg: i16) -> i32;
    pub fn ref_Post_Process_reset(st: *mut c_void) -> i32;

    // pow2.c
    pub fn ref_Pow2(e: i16, f: i16) -> i32;

    // pre_proc.c
    pub fn ref_Pre_Process(st: *mut c_void, signal: *mut i16, lg: i16) -> i32;

    // pred_lt.c
    pub fn ref_Pred_lt_3or6(exc: *mut i16, t0: i16, frac: i16, l_subfr: i16, flag3: i16);

    // preemph.c
    pub fn ref_preemphasis(st: *mut c_void, sig: *mut i16, g: i16, l: i16) -> i32;
    pub fn ref_preemphasis_reset(st: *mut c_void) -> i32;

    // pstfilt.c
    pub fn ref_Post_Filter(st: *mut c_void, mode: i32, syn: *mut i16, az: *mut i16) -> i32;
    pub fn ref_Post_Filter_reset(st: *mut c_void) -> i32;

    // q_gain_c.c
    pub fn ref_q_gain_code(
        mode: i32,
        exp: i16,
        frac: i16,
        gain: *mut i16,
        qe122: *mut i16,
        qe: *mut i16,
    ) -> i16;

    // q_plsf_3.c
    pub fn ref_Q_plsf_3(
        st: *mut c_void,
        mode: i32,
        lsp: *mut i16,
        lsp_q: *mut i16,
        ind: *mut i16,
        pi: *mut i16,
    );

    // q_plsf_5.c
    pub fn ref_Q_plsf_5(
        st: *mut c_void,
        l1: *mut i16,
        l2: *mut i16,
        q1: *mut i16,
        q2: *mut i16,
        ind: *mut i16,
    );

    // qgain475.c
    pub fn ref_MR475_gain_quant(
        pred: *mut [i16; 8],
        e0: i16,
        f0: i16,
        ec0: *mut i16,
        fc0: *mut i16,
        te0: i16,
        tf0: i16,
        code: *mut i16,
        e1: i16,
        f1: i16,
        ec1: *mut i16,
        fc1: *mut i16,
        te1: i16,
        tf1: i16,
        gp_limit: i16,
        p0: *mut i16,
        c0: *mut i16,
        p1: *mut i16,
        c1: *mut i16,
    ) -> i16;

    // qgain795.c
    pub fn ref_MR795_gain_quant(
        st: *mut c_void,
        res: *mut i16,
        exc: *mut i16,
        code: *mut i16,
        frac_coeff: *mut i16,
        exp_coeff: *mut i16,
        exp_code_en: i16,
        frac_code_en: i16,
        exp_gcode0: i16,
        frac_gcode0: i16,
        l_subfr: i16,
        cod_gain_frac: i16,
        cod_gain_exp: i16,
        gp_limit: i16,
        gain_pit: *mut i16,
        gain_cod: *mut i16,
        qua_ener_mr122: *mut i16,
        qua_ener: *mut i16,
        anap: *mut *mut i16,
    );

    // qua_gain.c
    pub fn ref_Qua_gain(
        mode: i32,
        exp_gcode0: i16,
        frac_gcode0: i16,
        frac: *mut i16,
        exp: *mut i16,
        gp_limit: i16,
        gp: *mut i16,
        gc: *mut i16,
        q1: *mut i16,
        q2: *mut i16,
    ) -> i16;

    // r_fft.c
    pub fn ref_r_fft(farray: *mut i16);

    // reorder.c
    pub fn ref_Reorder_lsf(lsf: *mut i16, min_dist: i16, n: i16);

    // residu.c
    pub fn ref_Residu(a: *mut i16, x: *mut i16, y: *mut i16, lg: i16);

    // s10_8pf.c
    pub fn ref_search_10and8i40(
        nb_pulse: i16,
        step: i16,
        nb_tracks: i16,
        dn: *mut i16,
        rr: *mut [i16; 40],
        ipos: *mut i16,
        pos_max: *mut i16,
        codvec: *mut i16,
    );

    // set_sign.c
    pub fn ref_set_sign12k2(
        dn: *mut i16,
        cn: *mut i16,
        sign: *mut i16,
        pos_max: *mut i16,
        nb_track: i16,
        ipos: *mut i16,
        step: i16,
    );

    // sid_sync.c
    pub fn ref_sid_sync(st: *mut c_void, mode: i32, tx_type: *mut i32);
    pub fn ref_sid_sync_exit(st: *mut *mut c_void);
    pub fn ref_sid_sync_init(st: *mut *mut c_void) -> i32;

    // sp_dec.c
    pub fn ref_Speech_Decode_Frame(
        st: *mut c_void,
        mode: i32,
        serial: *mut i16,
        frame_type: i32,
        synth: *mut i16,
    ) -> i32;
    pub fn ref_Speech_Decode_Frame_exit(st: *mut *mut c_void);
    pub fn ref_Speech_Decode_Frame_init(st: *mut *mut c_void, id: *const u8) -> i32;

    // sp_enc.c
    pub fn ref_Speech_Encode_Frame(
        st: *mut c_void,
        mode: i32,
        speech: *mut i16,
        serial: *mut i16,
        used_mode: *mut i32,
    ) -> i32;
    pub fn ref_Speech_Encode_Frame_exit(st: *mut *mut c_void);
    pub fn ref_Speech_Encode_Frame_init(st: *mut *mut c_void, dtx: i32, id: *const u8) -> i32;
    pub fn ref2_Speech_Encode_Frame(
        st: *mut c_void,
        mode: i32,
        speech: *mut i16,
        serial: *mut i16,
        used_mode: *mut i32,
    ) -> i32;
    pub fn ref2_Speech_Encode_Frame_exit(st: *mut *mut c_void);
    pub fn ref2_Speech_Encode_Frame_init(st: *mut *mut c_void, dtx: i32, id: *const u8) -> i32;

    // sqrt_l.c
    pub fn ref_sqrt_l_exp(x: i32, e: *mut i16) -> i32;

    // syn_filt.c
    pub fn ref_Syn_filt(a: *mut i16, x: *mut i16, y: *mut i16, lg: i16, mem: *mut i16, upd: i16);

    // vad1.c
    pub fn ref_vad1(st: *mut c_void, in_buf: *mut i16) -> i16;
    pub fn ref_vad1_reset(st: *mut c_void) -> i32;

    // vad2.c
    pub fn ref_vad2(farray: *mut i16, st: *mut c_void) -> i16;

    // weight_a.c
    pub fn ref_Weight_Ai(a: *mut i16, fac: *const i16, a_exp: *mut i16);
}
