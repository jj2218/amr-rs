//! The 3GPP TS 26.173 AMR-WB reference C code, the unit-test oracle: every symbol it defines is
//! prefixed `refwb_` (see build.rs). Every function the tests call is declared here, once, with
//! the reference signature (`Word16 = i16`, `Word32 = i32`, `Flag = i32`, a state struct =
//! `c_void`: callers `.cast()` their `#[repr(C)]` mirror); [`Decoder`] and [`Encoder`] wrap the
//! decoder's and encoder's entry points.
//!
//! The reference keeps its overflow flag in one global (`refwb_Overflow`), shared by every
//! thread: hold [`lock`] while calling into it (tests run in parallel).
//!
//! It includes CR 26.173-0027..29 (`dtx_vad_hist`: a NO_DATA frame during speech is DTX only
//! after 8 frames without VAD), which the Rust port deliberately leaves out (a live patent).
//! Differential tests must not send NO_DATA frames that the rule would treat differently.
#![allow(non_upper_case_globals, non_snake_case)]

/// The workbench's `.cache/` (the main checkout's from a git worktree): the downloads.
pub const CACHE_DIR: &str = env!("CACHE_DIR");

use std::ffi::{c_long, c_void};
use std::sync::{Mutex, MutexGuard};

unsafe extern "C" {
    /// The reference's global overflow flag (`Flag Overflow` in basicop2.c).
    pub static mut refwb_Overflow: i32;

    /// `dec_main.c`: allocates and resets a decoder state.
    pub fn refwb_Init_decoder(state: *mut *mut c_void);
    pub fn refwb_Close_decoder(state: *mut c_void);
    pub fn refwb_Reset_decoder(state: *mut c_void, reset_all: i16);
    /// One frame: `prms` is the serial bit array (±127 per bit), `frame_type` `RX_*`.
    pub fn refwb_decoder(
        mode: i16,
        prms: *mut i16,
        synth16k: *mut i16,
        frame_length: *mut i16,
        state: *mut c_void,
        frame_type: i16,
    );
    /// `cod_main.c`: allocates and resets an encoder state.
    pub fn refwb_Init_coder(state: *mut *mut c_void);
    pub fn refwb_Close_coder(state: *mut c_void);
    pub fn refwb_Reset_encoder(state: *mut c_void, reset_all: i16);
    /// One frame: `mode` in (0..=8), out: `MRDTX` (9) for a SID/NO_DATA frame; `prms` the
    /// serial bits (±127), `ser_size` their count.
    pub fn refwb_coder(
        mode: *mut i16,
        speech16k: *mut i16,
        prms: *mut i16,
        ser_size: *mut i16,
        state: *mut c_void,
        allow_dtx: i16,
    );
    /// `homing.c`
    pub fn refwb_encoder_homing_frame_test(input: *mut i16) -> i16;
    pub fn refwb_decoder_homing_frame_test(prms: *mut i16, mode: i16) -> i16;
    pub fn refwb_decoder_homing_frame_test_first(prms: *mut i16, mode: i16) -> i16;
}

static LOCK: Mutex<()> = Mutex::new(());

/// Serialises use of the reference code (its global flag); a panicking holder doesn't poison it.
pub fn lock() -> MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Reads the global overflow flag (hold [`lock`]).
pub fn overflow() -> bool {
    // SAFETY: a plain int the C code reads and writes; callers hold `lock`.
    unsafe { refwb_Overflow != 0 }
}

/// Clears the global overflow flag (hold [`lock`]).
pub fn clear_overflow() {
    // SAFETY: as `overflow`.
    unsafe { refwb_Overflow = 0 }
}

/// Runs `f` (calls into the reference) holding [`lock`] (the reference's overflow flag is
/// global).
pub fn with_ref<T>(f: impl FnOnce() -> T) -> T {
    let _l = lock();
    f()
}

/// The reference decoder's frame loop (`decoder.c` `main`) as it runs on `.awb` (MIME) and
/// ITU input: SID, NO_DATA and lost frames take the last mode (`Read_serial`'s `prev_mode`),
/// homing per TS 26.173, the 2 LSBs cleared (14-bit output).
pub struct Decoder {
    st: *mut c_void,
    mode_old: i16,
    reset_flag: i16,
    reset_flag_old: i16,
}

/// `RX_NO_DATA` and `RX_SPEECH_LOST` (`dtx.h`): frames without a mode of their own.
const RX_SPEECH_LOST: i16 = 2;
const RX_NO_DATA: i16 = 7;
/// `RX_SID_FIRST`..=`RX_SID_BAD`.
const RX_SID_FIRST: i16 = 4;
const RX_SID_BAD: i16 = 6;

impl Decoder {
    pub fn new() -> Self {
        let mut st = std::ptr::null_mut();
        // SAFETY: Init_decoder allocates and writes the state pointer.
        unsafe { refwb_Init_decoder(&mut st) };
        Self {
            st,
            mode_old: 0,
            reset_flag: 0,
            reset_flag_old: 1,
        }
    }

    /// Decodes one frame; `prms` holds the frame's bits (35 for SID frames, none read for
    /// NO_DATA), at least 477 words (the reference reads up to the largest mode).
    pub fn decode(
        &mut self,
        mut mode: i16,
        frame_type: i16,
        prms: &mut [i16],
        out: &mut [i16; 320],
    ) {
        assert!(prms.len() >= 477);
        let _g = lock();
        let p = prms.as_mut_ptr();
        // SAFETY: `prms` holds every bit the reference reads, `out` 320 samples, `st` is live.
        unsafe {
            if frame_type == RX_NO_DATA || frame_type == RX_SPEECH_LOST {
                mode = self.mode_old;
                self.reset_flag = 0;
            } else {
                if (RX_SID_FIRST..=RX_SID_BAD).contains(&frame_type) {
                    mode = self.mode_old; // Read_serial: `*mode = st->prev_mode`
                }
                self.mode_old = mode;
                if self.reset_flag_old == 1 {
                    self.reset_flag = refwb_decoder_homing_frame_test_first(p, mode);
                }
            }
            if self.reset_flag != 0 && self.reset_flag_old != 0 {
                out.fill(0x0008); // EHF_MASK
            } else {
                let mut len = 0;
                refwb_decoder(mode, p, out.as_mut_ptr(), &mut len, self.st, frame_type);
                for s in out.iter_mut() {
                    *s &= !3;
                }
            }
            if self.reset_flag_old == 0 {
                self.reset_flag = refwb_decoder_homing_frame_test(p, mode);
            }
            if self.reset_flag != 0 {
                refwb_Reset_decoder(self.st, 1);
            }
        }
        self.reset_flag_old = self.reset_flag;
    }
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: `st` came from Init_decoder and is freed once.
        unsafe { refwb_Close_decoder(self.st) };
    }
}

/// The reference encoder's frame loop (`coder.c` `main`, default bitstream format): homing per
/// TS 26.173, the 2 LSBs cleared (14-bit input), the TX frame type from `Write_serial`.
pub struct Encoder {
    st: *mut c_void,
    allow_dtx: bool,
    // `TX_State` (bits.c)
    sid_update_counter: i16,
    sid_handover_debt: i16,
    prev_ft: i16,
}

/// `TX_SPEECH`, `TX_SID_FIRST`, `TX_SID_UPDATE`, `TX_NO_DATA` (`dtx.h`); `MRDTX` (`cnst.h`).
const TX_SPEECH: i16 = 0;
const TX_SID_FIRST: i16 = 1;
const TX_SID_UPDATE: i16 = 2;
const TX_NO_DATA: i16 = 3;
const MRDTX: i16 = 9;

impl Encoder {
    pub fn new(allow_dtx: bool) -> Self {
        let mut st = std::ptr::null_mut();
        // SAFETY: Init_coder allocates and writes the state pointer.
        unsafe { refwb_Init_coder(&mut st) };
        Self {
            st,
            allow_dtx,
            sid_update_counter: 3,
            sid_handover_debt: 0,
            prev_ft: TX_SPEECH,
        }
    }

    /// Encodes one frame at `mode` (0..=8) into `out` as a `.cod` vector frame stores it:
    /// 0x6b21, the TX frame type, `mode`, then one ±127 word per bit. Returns the words written.
    pub fn encode(&mut self, mode: i16, speech: &[i16; 320], out: &mut [i16; 480]) -> usize {
        let _g = lock();
        let mut signal = *speech;
        let mut prms = [0i16; 477];
        let mut coding_mode = mode;
        let mut nb_bits = 0;
        // SAFETY: `signal` holds 320 samples, `prms` the largest frame, `st` is live.
        unsafe {
            let reset = refwb_encoder_homing_frame_test(signal.as_mut_ptr());
            for s in &mut signal {
                *s &= !3;
            }
            refwb_coder(
                &mut coding_mode,
                signal.as_mut_ptr(),
                prms.as_mut_ptr(),
                &mut nb_bits,
                self.st,
                i16::from(self.allow_dtx),
            );
            if reset != 0 {
                refwb_Reset_encoder(self.st, 1);
            }
        }
        // Write_serial (bits.c)
        let frame_type = if coding_mode == MRDTX {
            self.sid_update_counter -= 1;
            if self.prev_ft == TX_SPEECH {
                self.sid_update_counter = 3;
                TX_SID_FIRST
            } else if self.sid_handover_debt > 0 && self.sid_update_counter > 2 {
                self.sid_handover_debt -= 1;
                TX_SID_UPDATE
            } else if self.sid_update_counter == 0 {
                self.sid_update_counter = 8;
                TX_SID_UPDATE
            } else {
                TX_NO_DATA
            }
        } else {
            self.sid_update_counter = 8;
            TX_SPEECH
        };
        self.prev_ft = frame_type;
        let n = nb_bits as usize;
        out[..3].copy_from_slice(&[0x6b21, frame_type, mode]);
        out[3..3 + n].copy_from_slice(&prms[..n]);
        3 + n
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: `st` came from Init_coder and is freed once.
        unsafe { refwb_Close_coder(self.st) };
    }
}

unsafe extern "C" {
    // libc stdio: the `FILE *` the reference's serial reader and writer take (`tmpfile`)
    pub fn fclose(f: *mut c_void) -> i32;
    pub fn fread(p: *mut c_void, size: usize, n: usize, f: *mut c_void) -> usize;
    pub fn ftell(f: *mut c_void) -> c_long;
    pub fn fwrite(p: *const c_void, size: usize, n: usize, f: *mut c_void) -> usize;
    pub fn rewind(f: *mut c_void);
    pub fn tmpfile() -> *mut c_void;

    // agc2.c
    pub fn refwb_agc2(sig_in: *mut i16, sig_out: *mut i16, l_trm: i16);

    // autocorr.c
    pub fn refwb_Autocorr(x: *mut i16, m: i16, r_h: *mut i16, r_l: *mut i16);

    // az_isp.c
    pub fn refwb_Az_isp(a: *mut i16, isp: *mut i16, old_isp: *mut i16);

    // basicop2.c
    pub fn refwb_div_s(a: i16, b: i16) -> i16;
    pub fn refwb_L_shl(a: i32, b: i16) -> i32;
    pub fn refwb_L_shr(a: i32, b: i16) -> i32;
    pub fn refwb_L_shr_r(a: i32, b: i16) -> i32;
    pub fn refwb_norm_l(a: i32) -> i16;
    pub fn refwb_norm_s(a: i16) -> i16;
    pub fn refwb_round(a: i32) -> i16;
    pub fn refwb_shl(a: i16, b: i16) -> i16;
    pub fn refwb_shr(a: i16, b: i16) -> i16;

    // bits.c
    pub fn refwb_Close_read_serial(st: *mut c_void) -> i16;
    pub fn refwb_Close_write_serial(st: *mut c_void) -> i16;
    pub fn refwb_Init_read_serial(st: *mut *mut c_void) -> i16;
    pub fn refwb_Init_write_serial(st: *mut *mut c_void) -> i16;
    pub fn refwb_Read_serial(
        fp: *mut c_void,
        prms: *mut i16,
        frame_type: *mut i16,
        mode: *mut i16,
        st: *mut c_void,
        format: i16,
    ) -> i16;
    pub fn refwb_Write_serial(
        fp: *mut c_void,
        prms: *mut i16,
        coding_mode: i16,
        mode: i16,
        st: *mut c_void,
        format: i16,
    );

    // c2t64fx.c
    pub fn refwb_ACELP_2t64_fx(
        dn: *mut i16,
        cn: *mut i16,
        h: *mut i16,
        code: *mut i16,
        y: *mut i16,
        index: *mut i16,
    );

    // c4t64fx.c
    pub fn refwb_ACELP_4t64_fx(
        dn: *mut i16,
        cn: *mut i16,
        h: *mut i16,
        code: *mut i16,
        y: *mut i16,
        nbbits: i16,
        ser_size: i16,
        index: *mut i16,
    );

    // convolve.c
    pub fn refwb_Convolve(x: *mut i16, h: *mut i16, y: *mut i16, l: i16);

    // cor_h_x.c
    pub fn refwb_cor_h_x(h: *mut i16, x: *mut i16, dn: *mut i16);

    // decim54.c
    pub fn refwb_Decim_12k8(sig16k: *mut i16, lg: i16, sig12k8: *mut i16, mem: *mut i16);
    pub fn refwb_Oversamp_16k(sig12k8: *mut i16, lg: i16, sig16k: *mut i16, mem: *mut i16);

    // deemph.c
    pub fn refwb_Deemph2(x: *mut i16, mu: i16, lg: i16, mem: *mut i16);
    pub fn refwb_Deemph_32(hi: *mut i16, lo: *mut i16, y: *mut i16, mu: i16, l: i16, mem: *mut i16);

    // dtx.c
    pub fn refwb_dtx_buffer(st: *mut c_void, isf: *mut i16, enr: i32, mode: i16) -> i16;
    pub fn refwb_dtx_enc(
        st: *mut c_void,
        isf: *mut i16,
        exc2: *mut i16,
        prms: *mut *mut i16,
    ) -> i16;
    pub fn refwb_dtx_enc_exit(st: *mut *mut c_void);
    pub fn refwb_dtx_enc_init(st: *mut *mut c_void, isf_init: *const i16) -> i16;
    pub fn refwb_tx_dtx_handler(st: *mut c_void, vad: i16, mode: *mut i16);

    // g_pitch.c
    pub fn refwb_G_pitch(xn: *mut i16, y1: *mut i16, g_coeff: *mut i16, l: i16) -> i16;

    // gpclip.c
    pub fn refwb_Gp_clip(ser_size: i16, mem: *mut i16) -> i16;
    pub fn refwb_Gp_clip_test_gain_pit(ser_size: i16, gain: i16, mem: *mut i16);
    pub fn refwb_Gp_clip_test_isf(ser_size: i16, isf: *mut i16, mem: *mut i16);

    // hp400.c
    pub fn refwb_HP400_12k8(signal: *mut i16, lg: i16, mem: *mut i16);

    // hp50.c
    pub fn refwb_HP50_12k8(signal: *mut i16, lg: i16, mem: *mut i16);

    // hp6k.c
    pub fn refwb_Filt_6k_7k(signal: *mut i16, lg: i16, mem: *mut i16);

    // hp7k.c
    pub fn refwb_Filt_7k(signal: *mut i16, lg: i16, mem: *mut i16);

    // hp_wsp.c
    pub fn refwb_scale_mem_Hp_wsp(mem: *mut i16, exp: i16);

    // isp_az.c
    pub fn refwb_Isp_Az(isp: *mut i16, a: *mut i16, m: i16, adaptive_scaling: i16);

    // isp_isf.c
    pub fn refwb_Isf_isp(isf: *mut i16, isp: *mut i16, m: i16);
    pub fn refwb_Isp_isf(isp: *mut i16, isf: *mut i16, m: i16);

    // lag_wind.c
    pub fn refwb_Lag_window(r_h: *mut i16, r_l: *mut i16);

    // levinson.c
    pub fn refwb_Levinson(rh: *mut i16, rl: *mut i16, a: *mut i16, rc: *mut i16, mem: *mut i16);

    // log2.c
    pub fn refwb_Log2(x: i32, e: *mut i16, f: *mut i16);

    // lp_dec2.c
    pub fn refwb_LP_Decim2(x: *mut i16, l: i16, mem: *mut i16);

    // math_op.c
    pub fn refwb_Dot_product12(x: *mut i16, y: *mut i16, lg: i16, exp: *mut i16) -> i32;
    pub fn refwb_Pow2(exponant: i16, fraction: i16) -> i32;

    // oper_32b.c
    pub fn refwb_Div_32(n: i32, hi: i16, lo: i16) -> i32;
    pub fn refwb_Mpy_32_16(hi: i16, lo: i16, n: i16) -> i32;

    // p_med_ol.c
    pub fn refwb_Med_olag(prev: i16, old: *mut i16) -> i16;
    pub fn refwb_Pitch_med_ol(
        wsp: *mut i16,
        l_min: i16,
        l_max: i16,
        l_frame: i16,
        l_0: i16,
        gain: *mut i16,
        hp_wsp_mem: *mut i16,
        old_hp_wsp: *mut i16,
        wght_flg: i16,
    ) -> i16;

    // ph_disp.c
    pub fn refwb_Phase_dispersion(
        gain_code: i16,
        gain_pit: i16,
        code: *mut i16,
        mode: i16,
        disp_mem: *mut i16,
    );

    // pitch_f4.c
    pub fn refwb_Pitch_fr4(
        exc: *mut i16,
        xn: *mut i16,
        h: *mut i16,
        t0_min: i16,
        t0_max: i16,
        pit_frac: *mut i16,
        i_subfr: i16,
        t0_fr2: i16,
        t0_fr1: i16,
        l_subfr: i16,
    ) -> i16;

    // pred_lt4.c
    pub fn refwb_Pred_lt4(exc: *mut i16, t0: i16, frac: i16, l_subfr: i16);

    // preemph.c
    pub fn refwb_Preemph(x: *mut i16, mu: i16, lg: i16, mem: *mut i16);
    pub fn refwb_Preemph2(x: *mut i16, mu: i16, lg: i16, mem: *mut i16);

    // q_gain2.c
    pub fn refwb_Q_gain2(
        xn: *mut i16,
        y1: *mut i16,
        q_xn: i16,
        y2: *mut i16,
        code: *mut i16,
        g_coeff: *mut i16,
        l_subfr: i16,
        nbits: i16,
        gain_pit: *mut i16,
        gain_cod: *mut i32,
        gp_clip: i16,
        mem: *mut i16,
    ) -> i16;

    // q_pulse.c
    pub fn refwb_quant_3p_3N1(p1: i16, p2: i16, p3: i16, n: i16) -> i32;
    pub fn refwb_quant_4p_4N(pos: *mut i16, n: i16) -> i32;
    pub fn refwb_quant_5p_5N(pos: *mut i16, n: i16) -> i32;
    pub fn refwb_quant_6p_6N_2(pos: *mut i16, n: i16) -> i32;

    // qisf_ns.c
    pub fn refwb_Qisf_ns(isf1: *mut i16, isf_q: *mut i16, ind: *mut i16);

    // qpisf_2s.c
    pub fn refwb_Qpisf_2s_36b(
        isf1: *mut i16,
        isf_q: *mut i16,
        past: *mut i16,
        ind: *mut i16,
        nb: i16,
    );
    pub fn refwb_Qpisf_2s_46b(
        isf1: *mut i16,
        isf_q: *mut i16,
        past: *mut i16,
        ind: *mut i16,
        nb: i16,
    );

    // residu.c
    pub fn refwb_Residu(a: *mut i16, m: i16, x: *mut i16, y: *mut i16, lg: i16);

    // scale.c
    pub fn refwb_Scale_sig(x: *mut i16, lg: i16, exp: i16);

    // syn_filt.c
    pub fn refwb_Syn_filt(
        a: *mut i16,
        m: i16,
        x: *mut i16,
        y: *mut i16,
        lg: i16,
        mem: *mut i16,
        update: i16,
    );
    pub fn refwb_Syn_filt_32(
        a: *mut i16,
        m: i16,
        exc: *mut i16,
        q: i16,
        hi: *mut i16,
        lo: *mut i16,
        lg: i16,
    );

    // updt_tar.c
    pub fn refwb_Updt_tar(x: *mut i16, x2: *mut i16, y: *mut i16, gain: i16, l: i16);

    // wb_vad.c
    pub fn refwb_ilog2(mant: i16) -> i16;
    pub fn refwb_wb_vad(st: *mut c_void, input: *mut i16) -> i16;
    pub fn refwb_wb_vad_exit(st: *mut *mut c_void);
    pub fn refwb_wb_vad_init(st: *mut *mut c_void) -> i16;
    pub fn refwb_wb_vad_tone_detection(st: *mut c_void, p_gain: i16);
}
