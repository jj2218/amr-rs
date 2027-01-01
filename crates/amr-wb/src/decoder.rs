//! The decoder: state (`Decoder_State`), one frame (`pvDecoder_AmrWb`), homing
//! (`homing_amr_wb_dec.cpp`) and the frame loop of opencore's `amrwb/wrapper.cpp`.

use alloc::boxed::Box;

use crate::basic_op::*;
use crate::bits::Bits;
use crate::cnst::*;
use crate::dtx::{DtxDecState, SPEECH};
use crate::excitation::*;
use crate::gains::{GainMem, dec_gain2_amr_wb};
use crate::lpc::*;
use crate::synthesis::{SynthState, synthesis_amr_wb};
use crate::tables::*;

/// Past excitation kept between frames.
const OLD_EXC: usize = PIT_MAX + L_INTERPOL;

/// `Decoder_State`.
#[derive(Clone)]
pub(crate) struct State {
    old_exc: [i16; OLD_EXC],
    ispold: [i16; M],
    isfold: [i16; M],
    isf_buf: [i16; L_MEANBUF * M],
    past_isfq: [i16; M],
    tilt_code: i16,
    q_old: i16,
    qsubfr: [i16; 4],
    l_gc_thres: i32,
    syn: SynthState,
    seed: i16,
    old_t0: i16,
    lag_hist: [i16; 5],
    dec_gain: GainMem,
    seed3: i16,
    disp_mem: [i16; 8],
    prev_bfi: bool,
    state: i16,
    first_frame: bool,
    dtx: DtxDecState,
    vad_hist: i16,
}

impl State {
    fn new() -> Self {
        Self {
            old_exc: [0; OLD_EXC],
            ispold: ISP_INIT,
            isfold: ISF_INIT,
            isf_buf: core::array::from_fn(|i| ISF_INIT[i % M]),
            past_isfq: [0; M],
            tilt_code: 0,
            q_old: Q_MAX,
            qsubfr: [Q_MAX; 4],
            l_gc_thres: 0,
            syn: SynthState::new(),
            seed: RANDOM_INITSEED,
            old_t0: 64,
            lag_hist: [64; 5],
            dec_gain: GainMem::new(),
            seed3: RANDOM_INITSEED,
            disp_mem: [0; 8],
            prev_bfi: false,
            state: 0,
            first_frame: true,
            dtx: DtxDecState::new(),
            vad_hist: 0,
        }
    }

    /// `pvDecoder_AmrWb_Reset(st, 0)`: the excitation and its predictors, after a comfort-noise
    /// frame.
    fn reset_excitation(&mut self) {
        self.old_exc.fill(0);
        self.past_isfq.fill(0);
        self.old_t0 = 64;
        self.first_frame = true;
        self.l_gc_thres = 0;
        self.tilt_code = 0;
        self.disp_mem.fill(0);
        self.q_old = Q_MAX;
        self.qsubfr = [Q_MAX; 4];
    }

    /// `pvDecoder_AmrWb`: one frame of `mode` (the previous mode for NO_DATA/lost frames).
    /// Inlined into `simd::decode`'s copies (one per instruction set).
    #[inline(always)]
    pub(crate) fn decode(
        &mut self,
        mode: usize,
        prms: &[i16],
        frame_type: RxFrameType,
        synth16k: &mut [i16; L_FRAME],
    ) {
        let mut prms = Bits::new(prms);
        let nb_bits = AMR_WB_COMPRESSED[mode];
        let mut exc2 = [0i16; L_FRAME12K8];
        let mut isf = [0i16; M];
        let mut hf_isf = [0i16; M16K];
        let mut aq = [0i16; NB_SUBFR * (M + 1)];

        let new_dtx_state = self.dtx.rx_handler(frame_type);
        if new_dtx_state != SPEECH {
            self.dtx.dec(&mut exc2, new_dtx_state, &mut isf, &mut prms);
        }
        use RxFrameType::*;
        let (bfi, unusable_frame) = match frame_type {
            SpeechBad | SpeechProbablyDegraded => (true, false),
            NoData | SpeechLost => (true, true),
            _ => (false, false),
        };
        if bfi {
            self.state = (self.state + 1).min(6);
        } else {
            self.state >>= 1;
        }
        if self.dtx.dtx_global_state == crate::dtx::DTX {
            self.state = 5;
            self.prev_bfi = false;
        } else if self.dtx.dtx_global_state == crate::dtx::DTX_MUTE {
            self.state = 5;
            self.prev_bfi = true;
        }
        if new_dtx_state == SPEECH {
            let vad_flag = prms.bit();
            if !bfi {
                self.vad_hist = if vad_flag == 0 {
                    add_int16(self.vad_hist, 1)
                } else {
                    0
                };
            }
        }

        if new_dtx_state != SPEECH {
            let mut ispnew = [0i16; M];
            isf_isp(&isf, &mut ispnew);
            isp_az(&ispnew, &mut aq, true);
            let isf_tmp = self.isfold;
            for (j, i_subfr) in (0..L_FRAME12K8).step_by(L_SUBFR).enumerate() {
                interp_hf_isf(&isf_tmp, &isf, j, &mut hf_isf);
                synthesis_amr_wb(
                    &aq[..M + 1],
                    &mut exc2[i_subfr..i_subfr + L_SUBFR],
                    0,
                    &mut synth16k[i_subfr * 5 / 4..],
                    1,
                    &mut hf_isf,
                    nb_bits,
                    new_dtx_state,
                    &mut self.syn,
                    self.vad_hist,
                    bfi,
                );
            }
            self.reset_excitation();
            self.isfold = isf;
            self.prev_bfi = bfi;
            self.dtx.dtx_global_state = new_dtx_state;
            return;
        }

        // past excitation, then this frame (+1 sample for the interpolation's look-ahead)
        let mut old_exc = [0i16; L_FRAME12K8 + 1 + OLD_EXC];
        old_exc[..OLD_EXC].copy_from_slice(&self.old_exc);
        let exc = OLD_EXC;

        // ISFs
        let mut ind = [0i16; 8];
        if nb_bits > NBBITS_7K {
            for (k, n) in ISF_BITS_46.into_iter().enumerate() {
                ind[k] = prms.parm(n);
            }
            dpisf_2s_46b(
                &ind,
                &mut isf,
                &mut self.past_isfq,
                &self.isfold,
                &mut self.isf_buf,
                bfi,
            );
        } else {
            for (k, n) in ISF_BITS_36.into_iter().enumerate() {
                ind[k] = prms.parm(n);
            }
            dpisf_2s_36b(
                &ind,
                &mut isf,
                &mut self.past_isfq,
                &self.isfold,
                &mut self.isf_buf,
                bfi,
            );
        }
        let mut ispnew = [0i16; M];
        isf_isp(&isf, &mut ispnew);
        if self.first_frame {
            self.first_frame = false;
            self.ispold = ispnew;
        }
        interpolate_isp(&self.ispold, &ispnew, &INTERPOL_FRAC, &mut aq);
        self.ispold = ispnew;

        // stability factor from the ISF distance to the previous frame
        let stab_fac = isf_stability(&isf, &self.isfold);
        let isf_tmp = self.isfold;
        self.isfold = isf;
        crate::stages::mark(crate::stages::D_PARAMS);

        let mut t0_min = 0i16;
        let mut q_new = 0i16;
        let mut code = [0i16; L_SUBFR];
        let mut excp = [0i16; L_SUBFR];
        let mut sub_exc2 = [0i16; L_SUBFR];
        for (sf, i_subfr) in (0..L_FRAME12K8).step_by(L_SUBFR).enumerate() {
            let absolute = sf == 0 || sf == 2 && nb_bits > NBBITS_7K;
            let (mut t0, mut t0_frac) = pitch_lag(&mut prms, nb_bits, absolute, &mut t0_min);
            if bfi {
                lagconceal(
                    &self.dec_gain.pbuf2,
                    &self.lag_hist,
                    &mut t0,
                    self.old_t0,
                    &mut self.seed3,
                    unusable_frame,
                );
                t0_frac = 0;
            }
            pred_lt4(&mut old_exc, exc + i_subfr, t0, t0_frac, L_SUBFR + 1);

            // low-pass the adaptive codebook (always for 6.60 and 8.85 kbit/s)
            let select = if unusable_frame {
                1
            } else if nb_bits <= NBBITS_9K {
                0
            } else {
                prms.bit()
            };
            if select == 0 {
                // saturating as TS 26.173 (opencore sums plain products and wraps the << 1)
                let e = &old_exc[exc + i_subfr - 1..];
                for i in 0..L_SUBFR {
                    let l = mul_16by16_to_int32(5898, e[i]);
                    let l = mac_16by16_to_int32(l, 20972, e[i + 1]);
                    code[i] = amr_wb_round(mac_16by16_to_int32(l, 5898, e[i + 2]));
                }
                old_exc[exc + i_subfr..exc + i_subfr + L_SUBFR].copy_from_slice(&code);
            }

            // algebraic codebook
            if unusable_frame {
                for c in code.iter_mut() {
                    *c = noise_gen_amrwb(&mut self.seed) >> 3;
                }
            } else if nb_bits <= NBBITS_7K {
                dec_acelp_2p_in_64(prms.parm(12), &mut code);
            } else {
                let (nbbits, widths) = codebook_4t(nb_bits);
                for (k, &n) in widths.iter().enumerate() {
                    ind[k] = prms.parm(n);
                }
                dec_acelp_4p_in_64(&ind, nbbits, &mut code);
            }
            preemph_amrwb_dec(&mut code, self.tilt_code);
            let lag = if t0_frac > 2 { t0 + 1 } else { t0 };
            pit_shrp(&mut code, lag, PIT_SHARP);

            // gains
            let (index, nbits) = if nb_bits <= NBBITS_9K {
                (prms.parm(6), 6)
            } else {
                (prms.parm(7), 7)
            };
            let (gain_pit, mut l_gain_code) = dec_gain2_amr_wb(
                index,
                nbits,
                &code,
                bfi,
                self.prev_bfi,
                self.state,
                unusable_frame,
                self.vad_hist,
                &mut self.dec_gain,
            );

            // scale the excitation to the code gain's headroom
            let tmp = (*self.qsubfr.iter().min().unwrap()).min(Q_MAX);
            q_new = 0;
            let mut lt = l_gain_code;
            while lt < 0x0800_0000 && q_new < tmp {
                lt <<= 1;
                q_new += 1;
            }
            let gain_code = amr_wb_round(lt);
            scale_signal(
                &mut old_exc[i_subfr..i_subfr + OLD_EXC + L_SUBFR],
                q_new - self.q_old,
            );
            self.q_old = q_new;

            if !bfi {
                self.lag_hist.copy_within(0..4, 1);
                self.lag_hist[0] = t0;
                self.old_t0 = t0;
            }

            // adaptive part at Q_exc = -3 for the voicing and the 8.85/6.60 pitch enhancer
            for i in 0..L_SUBFR {
                let e = old_exc[exc + i_subfr + i];
                sub_exc2[i] = shr3_round(e);
            }
            let pit_sharp = if nb_bits <= NBBITS_9K {
                let ps = shl_int16(gain_pit, 1);
                if ps > 16384 {
                    for i in 0..L_SUBFR {
                        let t = mult_int16(sub_exc2[i], ps);
                        excp[i] = amr_wb_round(mul_16by16_to_int32(t, gain_pit) >> 1);
                    }
                }
                ps
            } else {
                0
            };
            let voice_fac = voice_factor(&sub_exc2, -3, gain_pit, &code, gain_code);
            self.tilt_code = (voice_fac >> 2) + 8192;

            // total excitation (kept for the next subframes' pitch)
            let cur: &mut [i16; L_SUBFR] = (&mut old_exc[exc + i_subfr..][..L_SUBFR])
                .try_into()
                .unwrap();
            sub_exc2 = *cur;
            *cur = mix_exc(&code, gain_code, cur, gain_pit);
            let mut max = 1i32;
            for &t in cur.iter() {
                let t = t.wrapping_sub((t < 0) as i16);
                max |= (t ^ (t >> 15)) as i32;
            }
            let t = add_int16(norm_s(max as i16), q_new).wrapping_sub(1);
            self.qsubfr.copy_within(0..3, 1);
            self.qsubfr[0] = t;

            // phase dispersion and noise enhancer, for the synthesis only
            let disp_mode = if nb_bits <= NBBITS_7K {
                0
            } else if nb_bits <= NBBITS_9K {
                1
            } else {
                2
            };
            phase_dispersion(
                (l_gain_code >> 16) as i16,
                gain_pit,
                &mut code,
                disp_mode,
                &mut self.disp_mem,
            );
            let fac = mult_int16(stab_fac, 16384 - (voice_fac >> 1));
            l_gain_code = smooth_code_gain(l_gain_code, fac, &mut self.l_gc_thres);

            // pitch-sharpened code (tilt from the voicing) plus adaptive part
            let tmp = (voice_fac >> 3) + 4096;
            let gain_code = amr_wb_round(shl_int32(l_gain_code, q_new));
            // one L_msu per neighbour, as TS 26.173 (opencore summed the neighbours into a
            // 16-bit argument first, which wraps on loud codevectors)
            sub_exc2 = mix_exc(&tilt_code(&code, tmp), gain_code, &sub_exc2, gain_pit);
            if nb_bits <= NBBITS_9K && pit_sharp > 16384 {
                for i in 0..L_SUBFR {
                    excp[i] = add_int16(excp[i], sub_exc2[i]);
                }
                agc2_amr_wb(&sub_exc2, &mut excp);
                sub_exc2 = excp;
            }

            if nb_bits <= NBBITS_7K {
                interp_hf_isf(&isf_tmp, &isf, sf, &mut hf_isf);
            } else {
                self.syn.mem_syn_hf[..M16K - M].fill(0);
            }
            let corr_gain = if nb_bits >= NBBITS_24K {
                prms.parm(4)
            } else {
                0
            };
            crate::stages::mark(crate::stages::D_EXC);
            synthesis_amr_wb(
                &aq[sf * (M + 1)..(sf + 1) * (M + 1)],
                &mut sub_exc2,
                q_new,
                &mut synth16k[i_subfr + (i_subfr >> 2)..],
                corr_gain,
                &mut hf_isf,
                nb_bits,
                new_dtx_state,
                &mut self.syn,
                self.vad_hist,
                bfi,
            );
        }

        self.old_exc
            .copy_from_slice(&old_exc[L_FRAME12K8..L_FRAME12K8 + OLD_EXC]);
        scale_signal(&mut old_exc[exc..exc + L_FRAME12K8], -q_new);
        self.dtx
            .activity_update(&isf, &old_exc[exc..exc + L_FRAME12K8]);
        self.dtx.dtx_global_state = new_dtx_state;
        self.prev_bfi = bfi;
    }
}

/// The pitch lag of a subframe (integer part, quarters): absolute, or relative to `t0_min`,
/// which an absolute one moves for the next subframe.
fn pitch_lag(prms: &mut Bits, nb_bits: i16, absolute: bool, t0_min: &mut i16) -> (i16, i16) {
    let (quarter, half) = (|i: i16| (i >> 2, i & 3), |i: i16| (i >> 1, (i & 1) << 1));
    let low_rate = nb_bits <= NBBITS_9K;
    if !absolute {
        let (d, frac) = if low_rate {
            half(prms.parm(5))
        } else {
            quarter(prms.parm(6))
        };
        return (*t0_min + d, frac);
    }
    // quarter steps from PIT_MIN (not at the low rates), half steps from `t2`, whole ones from `t1`
    let (n, t2, t1) = if low_rate {
        (8, PIT_MIN, PIT_FR1_8B)
    } else {
        (9, PIT_FR2, PIT_FR1_9B)
    };
    let i = prms.parm(n);
    let i2 = (t2 - PIT_MIN) * 4;
    let i1 = i2 + (t1 - t2) * 2;
    let (base, (d, frac)) = if i < i2 {
        (PIT_MIN, quarter(i))
    } else if i < i1 {
        (t2, half(i - i2))
    } else {
        (t1, (i - i1, 0))
    };
    *t0_min = lag_range_start(base + d);
    (base + d, frac)
}

/// The ISFs of subframe `j`: `isf_old` and `isf` mixed by `INTERPOL_FRAC[j]` (the 16 low ISFs
/// of the 6.60 kbit/s and DTX high band).
fn interp_hf_isf(isf_old: &[i16; M], isf: &[i16; M], j: usize, hf_isf: &mut [i16; M16K]) {
    for i in 0..M {
        let l = mul_16by16_to_int32(isf_old[i], sub_int16(32767, INTERPOL_FRAC[j]));
        hf_isf[i] = amr_wb_round(mac_16by16_to_int32(l, isf[i], INTERPOL_FRAC[j]));
    }
}

/// `dhf_test`: whether the first `n` bits of `bits` are those of `mode`'s decoder homing frame.
/// At 23.85 kbit/s, whatever `n`, the whole frame but the high-band gains, as the C (its mask
/// takes one bit more at the second).
fn dhf_test(bits: &[i16], mode: usize, n: i16) -> bool {
    const DHF: [&[i16]; 9] = [
        &DFH_M7K, &DFH_M9K, &DFH_M12K, &DFH_M14K, &DFH_M16K, &DFH_M18K, &DFH_M20K, &DFH_M23K,
        &DFH_M24K,
    ];
    // 15 bits per word, the first one highest
    let same = |k: usize| (bits[k] != 0) == (DHF[mode][k / 15] >> (14 - k % 15) & 1 != 0);
    if mode == Mode::MD2385 as usize {
        (0..473).all(|k| matches!(k, 152..=155 | 257..=261 | 367..=370) || same(k))
    } else {
        (0..n as usize).all(same)
    }
}

/// AMR-WB decoder: one 20 ms frame of serial bits to 320 samples at 16 kHz.
///
/// The frame loop of the TS 26.173 reference decoder: NO_DATA and lost frames reuse the last
/// mode, decoder homing frames reset the decoder (and output the encoder homing pattern), and
/// the output is 14-bit (the 2 LSBs cleared).
///
/// Nothing received for a frame's 20 ms, whether the packet was lost or the sender paused (DTX):
/// decode [`Frame::no_data()`](crate::rfc4867::Frame::no_data); the decoder conceals the loss or
/// goes on with the comfort noise. Damaged bits: [`RxFrameType::SpeechBad`].
///
/// ```
/// use amr_wb::{Decoder, Dtx, Encoder, L_FRAME, Mode, rfc4867::Frame};
///
/// let mut dec = Decoder::new();
/// let mut pcm = [0i16; L_FRAME];
/// let received = Encoder::new(Dtx::Off).encode(Mode::MD1265, &pcm);
/// dec.decode_frame(&received, &mut pcm);
/// // The next frame was lost in transit: conceal it.
/// dec.decode_frame(&Frame::no_data(), &mut pcm);
/// ```
#[derive(Clone)]
pub struct Decoder {
    st: Box<State>,
    mode_old: Mode,
    reset_flag: bool,
    reset_flag_old: bool,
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
    /// A decoder in its initial (homed) state.
    #[must_use]
    pub fn new() -> Self {
        Self {
            st: Box::new(State::new()),
            mode_old: Mode::MD66,
            reset_flag: false,
            reset_flag_old: true,
        }
    }

    /// Back to the initial state.
    pub fn reset(&mut self) {
        *self.st = State::new();
        self.mode_old = Mode::MD66;
        self.reset_flag = false;
        self.reset_flag_old = true;
    }

    /// Decodes one frame as [`crate::rfc4867`] reads it or the encoder gives it:
    /// [`Decoder::decode`] with its three fields.
    pub fn decode_frame(&mut self, frame: &crate::rfc4867::Frame, out: &mut [i16; L_FRAME]) {
        self.decode(frame.frame_type, frame.mode, &frame.bits, out);
    }

    /// Decodes one frame. `bits` holds the frame's serial bits, one per element (0 or 1), in
    /// TS 26.173 parameter order: `mode.bits()` of them for speech frames, [`SID_BITS`] for
    /// SID frames. [`RxFrameType::NoData`] and [`RxFrameType::SpeechLost`] frames carry none:
    /// pass zeros (only the test for the decoder homing frame reads them, as the reference's).
    /// `mode` is ignored for SID, NO_DATA and lost frames: the last speech frame's is used (as
    /// the TS 26.173 reference does for `.awb` files; a SID's mode indication is not used).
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
        use RxFrameType::*;
        let mode = if matches!(frame_type, NoData | SpeechLost) {
            self.reset_flag = false;
            self.mode_old
        } else {
            // SID frames: the previous mode, as the reference reads `.awb` and ITU files
            // (`Read_serial`: `*mode = st->prev_mode`); their mode indication is ignored.
            let mode = if matches!(frame_type, SidFirst | SidUpdate | SidBad) {
                self.mode_old
            } else {
                mode
            };
            self.mode_old = mode;
            if self.reset_flag_old {
                self.reset_flag = dhf_test(bits, mode as usize, PRMNOFSF[mode as usize]);
            }
            mode
        };
        if self.reset_flag && self.reset_flag_old {
            out.fill(EHF_MASK);
        } else {
            crate::simd::decode(&mut self.st, mode as usize, bits, frame_type, out);
        }
        for s in out.iter_mut() {
            *s &= !3;
        }
        if !self.reset_flag_old {
            self.reset_flag = dhf_test(bits, mode as usize, AMR_WB_COMPRESSED[mode as usize]);
        }
        if self.reset_flag {
            *self.st = State::new();
        }
        self.reset_flag_old = self.reset_flag;
        crate::stages::mark(crate::stages::D_TAIL);
    }
}
