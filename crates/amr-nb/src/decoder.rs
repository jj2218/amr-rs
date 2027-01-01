//! The AMR-NB decoder: `Decoder_amr` (`dec_amr.cpp`), the frame wrapper (`sp_dec.cpp`) and the
//! TS 26.073 decoder homing, which opencore lacks.
//! Bit-exact port of opencore-amr 0.1.6 (Apache-2.0); conformance-tested against the official
//! 3GPP TS 26.074 test vectors (`just conform`).

use crate::basic_op::{add, energy, l_mult, l_shr, mult, round, shl};
use crate::cnst::{
    CodecMode, EHF, L_FRAME, L_FRAME_BY2, L_INTERPOL, L_SUBFR, M, MAX_PRM_SIZE, MAX_SERIAL_SIZE,
    MP1, Mode, PIT_MAX, RxFrameType, SHARPMAX, SHARPMIN,
};
use crate::dtx::{DtxDecDeps, DtxDecState, DtxState, build_cn_param, dtx_dec};
use crate::excitation::{
    PhDispState, dec_8i40_31bits, dec_10i40_35bits, dec_lag3, dec_lag6, decode_2i40_9bits,
    decode_2i40_11bits, decode_3i40_14bits, decode_4i40_17bits, ph_disp, ph_disp_lock,
    ph_disp_release, pred_lt_3or6, total_exc,
};
use crate::gains::{
    BgnScdState, CbGainAverageState, EcGainCodeState, EcGainPitchState, GcPredState, bgn_scd,
    cb_gain_average, d_gain_code, d_gain_pitch, dec_gain, ec_gain_code, ec_gain_code_update,
    ec_gain_pitch, ec_gain_pitch_update, ex_ctrl,
};
use crate::lpc::{
    DPlsfState, LspAvgState, d_plsf_3, d_plsf_5, int_lpc_1and3, int_lpc_1to3, int_lsf, lsf_lsp,
    lsp_avg,
};
use crate::post::filt::syn_filt;
use crate::post::post_pro::{PostProcessState, post_process};
use crate::post::pstfilt::{PostFilterState, post_filter};
use crate::tables;

const AZ_SIZE: usize = 4 * MP1;
const EXC_ENERGY_HIST_LEN: usize = 9;
const LTP_GAIN_HISTORY_LEN: usize = 9;
const PIT_MIN: i16 = 20;
const PIT_MIN_MR122: i16 = 18;
/// `old_exc` length and the offset of the current excitation (`exc`) inside it.
const OLD_EXC_LEN: usize = L_SUBFR + PIT_MAX + L_INTERPOL;
const EXC: usize = PIT_MAX + L_INTERPOL;

/// `Decoder_amrState`.
#[derive(Clone)]
struct DecoderAmr {
    old_exc: [i16; OLD_EXC_LEN],
    lsp_old: [i16; M],
    mem_syn: [i16; M],
    sharp: i16,
    old_t0: i16,
    prev_bf: i16,
    prev_pdf: i16,
    state: i16,
    exc_energy_hist: [i16; EXC_ENERGY_HIST_LEN],
    t0_lag_buff: i16,
    in_background_noise: i16,
    voiced_hangover: i16,
    ltp_gain_history: [i16; LTP_GAIN_HISTORY_LEN],
    background_state: BgnScdState,
    nodata_seed: i16,
    cb_gain_aver_state: CbGainAverageState,
    lsp_avg_st: LspAvgState,
    lsf_state: DPlsfState,
    ec_gain_p_st: EcGainPitchState,
    ec_gain_c_st: EcGainCodeState,
    pred_state: GcPredState,
    ph_disp_st: PhDispState,
    dtx_decoder_state: DtxDecState,
}

impl DecoderAmr {
    /// `Decoder_amr_init`.
    fn new() -> Self {
        Self {
            old_exc: [0; OLD_EXC_LEN],
            lsp_old: crate::tables::LSP_INIT_DATA,
            mem_syn: [0; M],
            sharp: SHARPMIN,
            old_t0: 40,
            prev_bf: 0,
            prev_pdf: 0,
            state: 0,
            exc_energy_hist: [0; EXC_ENERGY_HIST_LEN],
            t0_lag_buff: 40,
            in_background_noise: 0,
            voiced_hangover: 0,
            ltp_gain_history: [0; LTP_GAIN_HISTORY_LEN],
            background_state: BgnScdState::default(),
            nodata_seed: 21845,
            cb_gain_aver_state: CbGainAverageState::default(),
            lsp_avg_st: LspAvgState::default(),
            lsf_state: DPlsfState::default(),
            ec_gain_p_st: EcGainPitchState::default(),
            ec_gain_c_st: EcGainCodeState::default(),
            pred_state: GcPredState::default(),
            ph_disp_st: PhDispState::default(),
            dtx_decoder_state: DtxDecState::new(),
        }
    }

    /// `Decoder_amr_reset(MRDTX)`: all but the speech history that comfort noise continues from.
    fn reset_for_dtx(&mut self) {
        *self = Self {
            lsp_old: self.lsp_old,
            mem_syn: self.mem_syn,
            exc_energy_hist: self.exc_energy_hist,
            lsp_avg_st: self.lsp_avg_st.clone(),
            pred_state: self.pred_state,
            dtx_decoder_state: self.dtx_decoder_state.clone(),
            ..Self::new()
        };
    }

    /// `Decoder_amr`: decodes one frame of parameters into `synth`; `a_t` receives the four
    /// subframe LP filters for the post-filter.
    fn decode(
        &mut self,
        mode: CodecMode,
        parm: &mut [i16; MAX_PRM_SIZE + 1],
        frame_type: RxFrameType,
        synth: &mut [i16; L_FRAME],
        a_t: &mut [i16; AZ_SIZE],
    ) {
        use CodecMode::*;
        let new_dtx_state = self.dtx_decoder_state.rx_dtx_handler(frame_type);

        if new_dtx_state != DtxState::Speech {
            self.reset_for_dtx();
            dtx_dec(
                &mut self.dtx_decoder_state,
                DtxDecDeps {
                    mem_syn: &mut self.mem_syn,
                    lsf_state: &mut self.lsf_state,
                    pred_state: &mut self.pred_state,
                    aver_state: &mut self.cb_gain_aver_state,
                },
                new_dtx_state,
                mode,
                parm,
                synth,
                a_t,
            );
            lsf_lsp(&self.lsf_state.past_lsf_q, &mut self.lsp_old, M);
            lsp_avg(&mut self.lsp_avg_st, &self.lsf_state.past_lsf_q);
            self.dtx_decoder_state.dtx_global_state = new_dtx_state;
            return;
        }

        // Bad / lost frame handling.
        let (mut bfi, mut pdfi) = (0i16, 0i16);
        match frame_type {
            RxFrameType::SpeechBad | RxFrameType::NoData | RxFrameType::Onset => {
                bfi = 1;
                if matches!(frame_type, RxFrameType::NoData | RxFrameType::Onset) {
                    let m = mode as usize;
                    build_cn_param(
                        &mut self.nodata_seed,
                        tables::PRMNO[m] as usize,
                        mode.bitno(),
                        parm,
                        &tables::WINDOW_200_40,
                    );
                }
            }
            RxFrameType::SpeechDegraded => pdfi = 1,
            _ => {}
        }
        if bfi != 0 {
            self.state += 1;
        } else if self.state == 6 {
            self.state = 5;
        } else {
            self.state = 0;
        }
        if self.state > 6 {
            self.state = 6;
        }
        match self.dtx_decoder_state.dtx_global_state {
            DtxState::Dtx => {
                self.state = 5;
                self.prev_bf = 0;
            }
            DtxState::DtxMute => {
                self.state = 5;
                self.prev_bf = 1;
            }
            DtxState::Speech => {}
        }

        // LSP decoding and interpolation.
        let prev_lsf = self.lsf_state.past_lsf_q;
        let mut lsp_new = [0i16; M];
        let mut p = 0usize; // index into parm (the C `parm` pointer)
        if mode != MR122 {
            d_plsf_3(&mut self.lsf_state, mode, bfi, parm, &mut lsp_new);
            p += 3;
            int_lpc_1to3(&self.lsp_old, &lsp_new, a_t);
        } else {
            let mut lsp_mid = [0i16; M];
            d_plsf_5(&mut self.lsf_state, bfi, parm, &mut lsp_mid, &mut lsp_new);
            p += 5;
            int_lpc_1and3(&self.lsp_old, &lsp_mid, &lsp_new, a_t);
        }
        self.lsp_old = lsp_new;
        crate::stages::mark(crate::stages::D_LSP);

        let mut code = [0i16; L_SUBFR];
        let mut excp = [0i16; L_SUBFR];
        let mut exc_enhanced = [0i16; L_SUBFR];
        let mut lsf_i = [0i16; M];
        let mut t0 = 0i16; // C: uninitialised; Dec_lag6 only reads it for relative lags
        let mut t0_frac;
        let mut gain_index = 0i16;
        let mut gain_pit = 0i16;
        let mut gain_code;
        let mut even_subfr = 0i16;
        let mut subfr_nr = -1i16;

        for i_subfr in (0..L_FRAME).step_by(L_SUBFR) {
            subfr_nr += 1;
            even_subfr = 1 - even_subfr;
            let mut pit_flag = i_subfr as i16;
            if i_subfr == L_FRAME_BY2 && mode != MR475 && mode != MR515 {
                pit_flag = 0;
            }

            // Pitch lag and adaptive codebook.
            let index = parm[p];
            p += 1;
            if mode != MR122 {
                let flag4 = matches!(mode, MR475 | MR515 | MR59 | MR67) as i16;
                let (delta_frc_low, delta_frc_range) =
                    if mode == MR795 { (10, 19) } else { (5, 9) };
                let mut t0_min = (self.old_t0 - delta_frc_low).max(PIT_MIN);
                let mut t0_max = t0_min + delta_frc_range;
                if t0_max > PIT_MAX as i16 {
                    t0_max = PIT_MAX as i16;
                    t0_min = t0_max - delta_frc_range;
                }
                (t0, t0_frac) = dec_lag3(index, t0_min, t0_max, pit_flag, self.old_t0, flag4);
                self.t0_lag_buff = t0;
                if bfi != 0 {
                    if self.old_t0 < PIT_MAX as i16 {
                        self.old_t0 += 1;
                    }
                    t0 = self.old_t0;
                    t0_frac = 0;
                    if self.in_background_noise != 0
                        && self.voiced_hangover > 4
                        && matches!(mode, MR475 | MR515 | MR59)
                    {
                        t0 = self.t0_lag_buff;
                    }
                }
                pred_lt_3or6(&mut self.old_exc, EXC, t0, t0_frac, L_SUBFR as i16, 1);
            } else {
                t0_frac = dec_lag6(index, PIT_MIN_MR122, PIT_MAX as i16, pit_flag, &mut t0);
                if !(bfi == 0 && (pit_flag == 0 || index < 61)) {
                    self.t0_lag_buff = t0;
                    t0 = self.old_t0;
                    t0_frac = 0;
                }
                pred_lt_3or6(&mut self.old_exc, EXC, t0, t0_frac, L_SUBFR as i16, 0);
            }

            // Innovative (algebraic) codebook.
            match mode {
                MR102 => {
                    dec_8i40_31bits(&parm[p..p + 7], &mut code);
                    p += 7;
                }
                MR122 => {
                    // MR122: the pitch gain is coded before the codebook.
                    gain_pit = self.pitch_gain(mode, bfi, parm[p]);
                    dec_10i40_35bits(&parm[p + 1..p + 11], &mut code);
                    p += 11;
                }
                _ => {
                    let (index, sign) = (parm[p], parm[p + 1]);
                    p += 2;
                    match mode {
                        MR59 => decode_2i40_11bits(sign, index, &mut code),
                        MR67 => decode_3i40_14bits(sign, index, &mut code),
                        MR74 | MR795 => decode_4i40_17bits(sign, index, &mut code),
                        _ => decode_2i40_9bits(subfr_nr, sign, index, &mut code),
                    }
                }
            }
            let sharp = if mode == MR122 { gain_pit } else { self.sharp };
            let mut pit_sharp = shl(sharp, 1);
            // Pitch sharpening of the innovation.
            for i in (t0.max(0) as usize)..L_SUBFR {
                let temp = mult(code[i - t0 as usize], pit_sharp);
                code[i] = add(code[i], temp);
            }

            // Gains.
            if matches!(mode, MR795 | MR122) {
                if mode == MR795 {
                    gain_pit = self.pitch_gain(mode, bfi, parm[p]);
                    p += 1;
                }
                gain_code = if bfi == 0 {
                    d_gain_code(&mut self.pred_state, mode, parm[p], &code)
                } else {
                    ec_gain_code(&self.ec_gain_c_st, &mut self.pred_state, self.state)
                };
                p += 1;
            } else {
                // MR475: one index for two subframes.
                if mode != MR475 || even_subfr != 0 {
                    gain_index = parm[p];
                    p += 1;
                }
                (gain_pit, gain_code) = if bfi == 0 {
                    dec_gain(&mut self.pred_state, mode, gain_index, &code, even_subfr)
                } else {
                    (
                        ec_gain_pitch(&self.ec_gain_p_st, self.state),
                        ec_gain_code(&self.ec_gain_c_st, &mut self.pred_state, self.state),
                    )
                };
                ec_gain_pitch_update(&mut self.ec_gain_p_st, bfi, self.prev_bf, &mut gain_pit);
            }
            ec_gain_code_update(&mut self.ec_gain_c_st, bfi, self.prev_bf, &mut gain_code);
            pit_sharp = if mode == MR122 {
                gain_pit
            } else {
                gain_pit.min(SHARPMAX)
            };
            if mode == MR102 && self.old_t0 > (L_SUBFR + 5) as i16 {
                pit_sharp >>= 2;
            }

            if mode != MR475 || even_subfr == 0 {
                self.sharp = gain_pit.min(SHARPMAX);
            }
            pit_sharp = shl(pit_sharp, 1);
            if pit_sharp > 16384 {
                for (e, &x) in excp.iter_mut().zip(&self.old_exc[EXC..]) {
                    let temp = mult(x, pit_sharp);
                    let mut t = l_mult(temp, gain_pit);
                    if mode == MR122 {
                        t >>= 1;
                    }
                    *e = round(t);
                }
            }

            if bfi == 0 {
                self.ltp_gain_history.copy_within(1.., 0);
                self.ltp_gain_history[8] = gain_pit;
            }
            if (self.prev_bf != 0 || bfi != 0)
                && self.in_background_noise != 0
                && matches!(mode, MR475 | MR515 | MR59)
            {
                if gain_pit > 12288 {
                    gain_pit = ((gain_pit - 12288) >> 1) + 12288;
                }
                gain_pit = gain_pit.min(14745);
            }

            // Codebook gain smoothing in stationary background noise.
            int_lsf(
                &prev_lsf,
                &self.lsf_state.past_lsf_q,
                i_subfr as i16,
                &mut lsf_i,
            );
            let mut gain_code_mix = cb_gain_average(
                &mut self.cb_gain_aver_state,
                mode,
                gain_code,
                &lsf_i,
                &self.lsp_avg_st.lsp_mean_save,
                bfi,
                self.prev_bf,
                pdfi,
                self.prev_pdf,
                self.in_background_noise,
                self.voiced_hangover,
            );
            if mode > MR67 && mode != MR102 {
                gain_code_mix = gain_code;
            }

            // Total excitation.
            let (pitch_fac, tmp_shift) = if mode <= MR102 {
                (gain_pit, 1)
            } else {
                (gain_pit >> 1, 2)
            };
            exc_enhanced[..L_SUBFR].copy_from_slice(&self.old_exc[EXC..EXC + L_SUBFR]);
            total_exc(
                (&mut self.old_exc[EXC..EXC + L_SUBFR]).try_into().unwrap(),
                &code,
                pitch_fac,
                gain_code,
                tmp_shift,
            );

            // Phase dispersion (anti-sparseness).
            ph_disp_release(&mut self.ph_disp_st);
            if matches!(mode, MR475 | MR515 | MR59)
                && self.voiced_hangover > 3
                && self.in_background_noise != 0
                && bfi != 0
            {
                ph_disp_lock(&mut self.ph_disp_st);
            }
            crate::stages::mark(crate::stages::D_PARAMS);
            ph_disp(
                &mut self.ph_disp_st,
                mode,
                &mut exc_enhanced,
                gain_code_mix,
                gain_pit,
                &mut code,
                pitch_fac,
                tmp_shift,
            );
            crate::stages::mark(crate::stages::D_EXC);

            // Excitation energy (for error concealment).
            let l_temp = energy(0, &exc_enhanced) >> 1;
            let (sq, exp) = crate::math::sqrt_l_exp(l_temp);
            let l_temp = l_shr(sq, (exp >> 1) + 15);
            let exc_energy = (l_temp >> 2) as i16;

            if matches!(mode, MR475 | MR515 | MR59)
                && self.voiced_hangover > 5
                && self.in_background_noise != 0
                && self.state < 4
                && ((pdfi != 0 && self.prev_pdf != 0) || bfi != 0 || self.prev_bf != 0)
            {
                let careful_flag = (pdfi != 0 && bfi == 0) as i16;
                ex_ctrl(
                    &mut exc_enhanced,
                    exc_energy,
                    &self.exc_energy_hist,
                    self.voiced_hangover,
                    self.prev_bf,
                    careful_flag,
                );
            }
            if !(self.in_background_noise != 0 && (bfi != 0 || self.prev_bf != 0) && self.state < 4)
            {
                self.exc_energy_hist.copy_within(1.., 0);
                self.exc_energy_hist[8] = exc_energy;
            }

            // Synthesis.
            let az = &a_t[subfr_nr as usize * MP1..(subfr_nr as usize + 1) * MP1];
            let out = &mut synth[i_subfr..i_subfr + L_SUBFR];
            let x = if pit_sharp > 16384 {
                for (e, &x) in excp.iter_mut().zip(&exc_enhanced) {
                    *e = add(*e, x);
                }
                crate::post::agc::agc2(&exc_enhanced, &mut excp, L_SUBFR);
                &excp
            } else {
                &exc_enhanced
            };
            let ov = syn_filt(az, x, out, L_SUBFR, &mut self.mem_syn, false);
            // TS 26.073: on overflow (the reference's global flag, which `Syn_filt` sets) scale
            // the excitation down and re-synthesise. (opencore's Syn_filt reports nothing: this
            // branch was unreachable there.)
            if ov {
                for x in self.old_exc.iter_mut() {
                    *x >>= 2;
                }
                for x in exc_enhanced.iter_mut() {
                    *x >>= 2;
                }
                syn_filt(az, &exc_enhanced, out, L_SUBFR, &mut self.mem_syn, true);
            } else {
                self.mem_syn.copy_from_slice(&out[L_SUBFR - M..]);
            }
            self.old_exc.copy_within(L_SUBFR.., 0);
            self.old_t0 = t0;
            crate::stages::mark(crate::stages::D_SYNTH);
        }

        self.in_background_noise = bgn_scd(
            &mut self.background_state,
            &self.ltp_gain_history,
            synth,
            &mut self.voiced_hangover,
        );
        self.dtx_decoder_state
            .activity_update(&self.lsf_state.past_lsf_q, synth);
        self.prev_bf = bfi;
        self.prev_pdf = pdfi;
        lsp_avg(&mut self.lsp_avg_st, &self.lsf_state.past_lsf_q);
        self.dtx_decoder_state.dtx_global_state = new_dtx_state;
    }

    /// The pitch gain where it has an index of its own (MR795, MR122), or its concealment.
    fn pitch_gain(&mut self, mode: CodecMode, bfi: i16, index: i16) -> i16 {
        let mut gain = if bfi == 0 {
            d_gain_pitch(mode, index)
        } else {
            ec_gain_pitch(&self.ec_gain_p_st, self.state)
        };
        ec_gain_pitch_update(&mut self.ec_gain_p_st, bfi, self.prev_bf, &mut gain);
        gain
    }
}

/// `Bits2prm`: serial bits (one per `i16`) to codec parameters for `mode`.
fn bits2prm(
    mode: CodecMode,
    bits: &[i16; MAX_SERIAL_SIZE],
    prm: &mut [i16; MAX_PRM_SIZE + 1],
) -> usize {
    let mut b = 0;
    let widths = mode.bitno();
    for (p, &w) in prm.iter_mut().zip(widths) {
        let mut v: i16 = 0;
        for &bit in &bits[b..b + w as usize] {
            v = (v << 1) | (bit == 1) as i16; // the C's `Bin2int`: only BIT_1 counts
        }
        *p = v;
        b += w as usize;
    }
    widths.len()
}

/// Speech-mode parameters of the decoder homing frame per mode (TS 26.073 §5.3): the encoder's
/// output for an encoder homing frame from the reset state. Verified against opencore's encoder
/// by `homing::dhf_params_match_opencore_encoder`.
#[rustfmt::skip]
const DHF_PARAMS: [&[i16]; 8] = include!("dhf_params.in");

/// A bit-exact AMR-NB decoder (3GPP TS 26.073), including decoder homing.
///
/// Input is one frame of serial bits (one bit per `i16`, as in the 3GPP test vectors), its
/// receive frame type and codec mode; output is 160 samples of 13-bit PCM (left-aligned in `i16`).
///
/// Nothing received for a frame's 20 ms, whether the packet was lost or the sender paused (DTX):
/// decode [`Frame::no_data()`](crate::rfc4867::Frame::no_data); the decoder conceals the loss or
/// goes on with the comfort noise. Damaged bits: [`RxFrameType::SpeechBad`].
///
/// ```
/// use amr_nb::{Decoder, Dtx, Encoder, L_FRAME, Mode, rfc4867::Frame};
///
/// let mut dec = Decoder::new();
/// let mut pcm = [0i16; L_FRAME];
/// let received = Encoder::new(Dtx::Off).encode(Mode::MR122, &pcm);
/// dec.decode_frame(&received, &mut pcm);
/// // The next frame was lost in transit: conceal it.
/// dec.decode_frame(&Frame::no_data(), &mut pcm);
/// ```
#[derive(Clone)]
pub struct Decoder {
    amr: DecoderAmr,
    post_state: PostFilterState,
    post_hp_state: PostProcessState,
    prev_mode: Mode,
    homed: bool,
}

/// `Decoder { .. }`: the state is the codec's internal memory.
impl core::fmt::Debug for Decoder {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Decoder").finish_non_exhaustive()
    }
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    /// A decoder in the reset (homed) state.
    #[must_use]
    pub fn new() -> Self {
        Self {
            amr: DecoderAmr::new(),
            post_state: PostFilterState::default(),
            post_hp_state: PostProcessState::default(),
            prev_mode: Mode::MR475,
            homed: true,
        }
    }

    /// `Speech_Decode_Frame_reset`: back to the initial state.
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Decodes one frame. `bits` holds the frame's serial bits, one per element (0 or 1), in
    /// TS 26.073 parameter order: `mode.bits()` of them for speech frames, [`SID_BITS`] for
    /// SID frames. [`RxFrameType::NoData`] frames carry none: pass zeros (only the test for the
    /// decoder homing frame reads them, as the reference's). `mode` is ignored for NO_DATA
    /// frames: the last frame's is used (for a SID frame, `mode` is its mode indication), as
    /// the TS 26.073 reference does.
    ///
    /// [`SID_BITS`]: crate::SID_BITS
    pub fn decode(
        &mut self,
        frame_type: RxFrameType,
        mode: Mode,
        bits: &[i16; MAX_SERIAL_SIZE],
        out: &mut [i16; L_FRAME],
    ) {
        crate::stages::start();
        let mode = if frame_type == RxFrameType::NoData {
            self.prev_mode
        } else {
            mode
        };
        let mut prm = [0i16; MAX_PRM_SIZE + 1];
        let dhf = DHF_PARAMS[mode as usize];
        let first_sf = tables::PRMNOFSF[mode as usize] as usize;
        let is_dhf = |prm: &[i16], n: usize| prm[..n] == dhf[..n];

        bits2prm(mode.into(), bits, &mut prm);
        // Homed: a homing frame (checked up to the end of subframe 1) produces the EHF output.
        let mut reset = self.homed && is_dhf(&prm, first_sf);
        if reset {
            out.fill(EHF);
        } else {
            // Reuse the homing check's parameters when gsm_frame_decode would parse the same.
            self.gsm_frame_decode(frame_type, mode.into(), bits, &prm, out);
        }
        if !self.homed {
            reset = is_dhf(&prm, dhf.len());
        }
        if reset {
            self.reset();
        } else {
            self.prev_mode = mode;
        }
        self.homed = reset;
    }

    /// Decodes one frame as [`crate::rfc4867`] reads it or the encoder gives it:
    /// [`Decoder::decode`] with its three fields.
    pub fn decode_frame(&mut self, frame: &crate::rfc4867::Frame, out: &mut [i16; L_FRAME]) {
        self.decode(frame.frame_type, frame.mode, &frame.bits, out);
    }

    /// `GSMFrameDecode` (opencore `sp_dec.cpp`).
    fn gsm_frame_decode(
        &mut self,
        frame_type: RxFrameType,
        mode: CodecMode,
        bits: &[i16; MAX_SERIAL_SIZE],
        parsed: &[i16; MAX_PRM_SIZE + 1],
        synth: &mut [i16; L_FRAME],
    ) {
        let mut parm = *parsed;
        // `parsed` is bits2prm(mode, bits): valid unless a SID frame needs MRDTX's layout.
        if matches!(frame_type, RxFrameType::SidBad | RxFrameType::SidUpdate) {
            bits2prm(CodecMode::MRDTX, bits, &mut parm);
        }
        let mut az = [0i16; AZ_SIZE];
        self.amr.decode(mode, &mut parm, frame_type, synth, &mut az);
        crate::stages::mark(crate::stages::D_TAIL);
        post_filter(&mut self.post_state, mode, synth, &az);
        crate::stages::mark(crate::stages::D_POSTFILTER);
        post_process(&mut self.post_hp_state, synth, L_FRAME);
        for s in synth.iter_mut() {
            *s &= !7; // 13-bit output (0xfff8)
        }
        crate::stages::mark(crate::stages::D_POSTPROC);
    }
}

#[cfg(all(test, oracle))]
mod homing {
    use super::*;

    /// DHF parameters from opencore's encoder (ETS output format = 2).
    fn dhf_from_encoder(mode: CodecMode) -> Vec<i16> {
        let mut ehf = [EHF; L_FRAME];
        let mut out = [0i16; opencore_sys::ETS_WORDS];
        opencore_sys::NbEncoder::new(false).encode_ets(mode as i32, &mut ehf, &mut out);
        let bits: [i16; MAX_SERIAL_SIZE] = out[1..=MAX_SERIAL_SIZE].try_into().unwrap();
        let mut prm = [0i16; MAX_PRM_SIZE + 1];
        let n = bits2prm(mode, &bits, &mut prm);
        prm[..n].to_vec()
    }

    #[test]
    fn dhf_params_match_opencore_encoder() {
        for mode in &CodecMode::ALL[..8] {
            assert_eq!(
                DHF_PARAMS[*mode as usize],
                dhf_from_encoder(*mode),
                "{mode:?}"
            );
        }
    }

    /// Regenerates `dhf_params.in`:
    /// `cargo test -p amr-nb print_dhf_params -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn print_dhf_params() {
        println!(
            "// @generated by decoder::homing::print_dhf_params (opencore encoder output for the EHF)"
        );
        println!("[");
        for mode in &CodecMode::ALL[..8] {
            println!("    &{:?},", dhf_from_encoder(*mode));
        }
        println!("]");
    }
}

/// The decoder against the TS 26.073 reference decoder (`Speech_Decode_Frame`, as its
/// `decoder.c` drives it) on random frames: every RX frame type (bad and degraded speech, SID
/// first/update/bad, NO_DATA: the concealment paths), random modes and bits, mode switches.
/// Random bits are never a decoder homing frame, so the reference's homing logic is idle.
#[cfg(all(test, oracle))]
mod vs_ref {
    use super::*;
    use crate::testutil::Rng;

    fn run(seed: u64, frames: usize) {
        use RxFrameType::*;
        let mut g = Rng::new(seed);
        let mut dec = Decoder::new();
        let mut c_dec = ref26073_sys::Decoder::new();
        let types = [
            SpeechGood,
            SpeechGood,
            SpeechGood,
            SpeechGood,
            SpeechDegraded,
            Onset,
            SpeechBad,
            SidFirst,
            SidUpdate,
            SidBad,
            NoData,
        ];
        let mut mode = Mode::MR122;
        let mut ft = SpeechGood;
        for f in 0..frames {
            if g.u64().is_multiple_of(8) {
                mode = Mode::ALL[(g.u64() % 8) as usize];
            }
            if g.u64().is_multiple_of(4) {
                ft = types[(g.u64() % types.len() as u64) as usize];
            }
            let bits: [i16; MAX_SERIAL_SIZE] = core::array::from_fn(|_| (g.u64() & 1) as i16);
            let mut r = [0i16; L_FRAME];
            dec.decode(ft, mode, &bits, &mut r);
            let mut c = [0i16; L_FRAME];
            c_dec.decode(ft as i32, mode as i32, &bits, &mut c);
            assert_eq!(r, c, "seed {seed} frame {f}: {ft:?} {mode:?}");
        }
    }

    /// DTX muting with a low comfort-noise energy: a SID_UPDATE (random bits: log_en index
    /// <= 10 gives log_en <= 0), then NO_DATA past `DTX_MAX_EMPTY_THRESH` (mute, log_en -=
    /// 256: the reference goes negative, opencore and this port once clamped at 0). Found by
    /// `nb_decode_vs_ref` after 30 min.
    #[test]
    fn decoder_matches_ref_through_dtx_mute() {
        let mut g = Rng::new(61);
        for seed in 0..20 {
            let mut dec = Decoder::new();
            let mut c_dec = ref26073_sys::Decoder::new();
            let mode = Mode::ALL[(g.u64() % 8) as usize];
            let sid: [i16; MAX_SERIAL_SIZE] = core::array::from_fn(|_| (g.u64() & 1) as i16);
            for f in 0..130 {
                let ft = if f == 0 {
                    RxFrameType::SidUpdate
                } else {
                    RxFrameType::NoData
                };
                let mut r = [0i16; L_FRAME];
                dec.decode(ft, mode, &sid, &mut r);
                let mut c = [0i16; L_FRAME];
                c_dec.decode(ft as i32, mode as i32, &sid, &mut c);
                assert_eq!(r, c, "seed {seed} frame {f}: {ft:?} {mode:?}");
            }
        }
    }

    /// 166 s of a steady tone, then changing sounds: `cb_gain_average` counts the subframes since
    /// the last change, and the C's count stops at 32767 (8192 frames).
    #[test]
    fn decoder_matches_ref_after_a_long_steady_sound() {
        use crate::encoder::{Dtx, Encoder};
        for mode in [Mode::MR475, Mode::MR67, Mode::MR102] {
            let mut enc = Encoder::new(Dtx::Off);
            let mut dec = Decoder::new();
            let mut c_dec = ref26073_sys::Decoder::new();
            let mut g = Rng::new(5);
            let (mut hz, mut noise) = (440.0, 0);
            for f in 0..8400 {
                if f >= 8250 && f % 10 == 0 {
                    hz = 100.0 + (g.u64() % 3000) as f64;
                    noise = 1 + g.u64() % 4000;
                }
                let pcm: [i16; L_FRAME] = core::array::from_fn(|i| {
                    let t = core::f64::consts::TAU * hz * (f * L_FRAME + i) as f64 / 8000.0;
                    (6000.0 * t.sin()) as i16 + (g.u64() % (noise + 1)) as i16
                });
                let bits = enc.encode(mode, &pcm).bits;
                let mut r = [0i16; L_FRAME];
                dec.decode(RxFrameType::SpeechGood, mode, &bits, &mut r);
                let mut c = [0i16; L_FRAME];
                c_dec.decode(RxFrameType::SpeechGood as i32, mode as i32, &bits, &mut c);
                assert_eq!(r, c, "frame {f}: {mode:?}");
            }
        }
    }

    #[test]
    fn decoder_matches_ref_on_random_frames() {
        for seed in 0..20 {
            run(seed, 2000);
        }
    }
}
