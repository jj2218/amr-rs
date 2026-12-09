//! FFI to opencore-amr, used only as a test and benchmark oracle.
//!
//! Public interfaces (`interf_dec.h`/`interf_enc.h`, `dec_if.h`) plus internal functions that
//! the Rust ports are differentially tested against, each declared once (by its C name, under
//! its defining C file). Signatures follow the C headers, but a state or table-set struct is
//! `c_void` (callers `.cast()` their `#[repr(C)]` mirror) and `const` is not always kept.
//! Features: `nb` (AMR-NB codec), `wb` (AMR-WB decoder), `wbenc` (AMR-WB encoder: vo-amrwbenc).
#![allow(unsafe_code, missing_docs, non_snake_case, non_upper_case_globals)]

use std::ffi::c_void;

#[cfg(feature = "nb")]
unsafe extern "C" {
    pub fn Decoder_Interface_init() -> *mut c_void;
    pub fn Decoder_Interface_exit(state: *mut c_void);
    pub fn Decoder_Interface_Decode(state: *mut c_void, input: *const u8, out: *mut i16, bfi: i32);

    pub fn Encoder_Interface_init(dtx: i32) -> *mut c_void;
    pub fn Encoder_Interface_exit(state: *mut c_void);
    /// NB: despite the `const` in C, this overwrites `speech` (pre-processing in place).
    pub fn Encoder_Interface_Encode(
        state: *mut c_void,
        mode: i32,
        speech: *const i16,
        out: *mut u8,
        force_speech: i32,
    ) -> i32;
}

#[cfg(feature = "wb")]
unsafe extern "C" {
    /// RFC 4867 storage-format frames (ToC byte first), as `amrwb/wrapper.cpp`.
    pub fn D_IF_init() -> *mut c_void;
    pub fn D_IF_exit(state: *mut c_void);
    pub fn D_IF_decode(state: *mut c_void, input: *const u8, out: *mut i16, bfi: i32);

    /// `shim_wb.c`: the same frame loop on the serial parameter array (one `i16` per bit,
    /// ±127), as the TS 26.174 vectors store it. `frame_type` is `RX_*` (`dtx.h`).
    pub fn oc_wb_init() -> *mut c_void;
    pub fn oc_wb_exit(state: *mut c_void);
    pub fn oc_wb_decode(
        state: *mut c_void,
        mode: i16,
        frame_type: i16,
        prms: *mut i16,
        out: *mut i16,
    );
}

#[cfg(feature = "wbenc")]
unsafe extern "C" {
    /// `shim_wbenc.c`: vo-amrwbenc in its default output format, the TS 26.174 `.cod` layout
    /// (0x6b21, TX frame type, mode, one ±127 word per bit). `speech` is copied, not modified.
    pub fn vo_wbenc_init() -> *mut c_void;
    pub fn vo_wbenc_exit(state: *mut c_void);
    /// One 320-sample frame; `out` holds 480 words. Returns the words written.
    pub fn vo_wbenc_encode(
        state: *mut c_void,
        mode: i32,
        dtx: i32,
        speech: *const i16,
        out: *mut i16,
    ) -> i32;
}
#[cfg(feature = "nb")]
unsafe extern "C" {
    // agc.cpp
    pub fn energy_new_Wrapper(i: *mut i16, l: i16, ov: *mut i32) -> i32;
    pub fn energy_old_Wrapper(i: *mut i16, l: i16, ov: *mut i32) -> i32;

    // amrdecode.cpp
    pub fn AMRDecode(
        state: *mut c_void,
        frame_type: i32,
        bits: *mut u8,
        pcm: *mut i16,
        format: i32,
    ) -> i16;
    pub static If2DecBytesPerFrame: [i16; 16];
    pub static WmfDecBytesPerFrame: [i16; 16];

    // amrencode.cpp
    pub fn AMREncode(
        enc: *mut c_void,
        sid: *mut c_void,
        mode: i32,
        input: *mut i16,
        out: *mut u8,
        frame_type: *mut i32,
        format: i16,
    ) -> i16;
    pub fn AMREncodeExit(enc: *mut *mut c_void, sid: *mut *mut c_void);
    pub fn AMREncodeInit(enc: *mut *mut c_void, sid: *mut *mut c_void, dtx: i32) -> i16;
    pub fn AMREncodeReset(enc: *mut c_void, sid: *mut c_void) -> i16;
    pub static If2EncBytesPerFrame: [i16; 16];
    pub static WmfEncBytesPerFrame: [i16; 16];

    // az_lsp.cpp
    pub fn Chebps_Wrapper(x: i16, f: *mut i16, n: i16, o: *mut i32) -> i16;

    // bitno_tab.cpp
    pub static bitno_MR102: [i16; 39];
    pub static bitno_MR122: [i16; 57];
    pub static bitno_MR475: [i16; 17];
    pub static bitno_MR515: [i16; 19];
    pub static bitno_MR59: [i16; 19];
    pub static bitno_MR67: [i16; 19];
    pub static bitno_MR74: [i16; 19];
    pub static bitno_MR795: [i16; 23];
    pub static bitno_MRDTX: [i16; 5];
    pub static prmno: [i16; 9];
    pub static prmnofsf: [i16; 8];

    // bitreorder_tab.cpp
    pub static numCompressedBytes: [i16; 16];
    pub static numOfBits: [i16; 16];
    pub static reorderBits_MR102: [i16; 204];
    pub static reorderBits_MR122: [i16; 244];
    pub static reorderBits_MR475: [i16; 95];
    pub static reorderBits_MR515: [i16; 103];
    pub static reorderBits_MR59: [i16; 118];
    pub static reorderBits_MR67: [i16; 134];
    pub static reorderBits_MR74: [i16; 148];
    pub static reorderBits_MR795: [i16; 159];

    // c2_9pf.cpp
    pub static startPos: [i16; 16];
    pub static trackTable: [i16; 20];

    // c_g_aver.cpp
    pub fn Cb_gain_average(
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
        ov: *mut i32,
    ) -> i16;

    // calc_cor.cpp
    pub fn comp_corr(sig: *mut i16, l_frame: i16, lag_max: i16, lag_min: i16, corr: *mut i32);

    // cbsearch.cpp
    pub fn cbsearch(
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
        t: *mut c_void,
        o: *mut i32,
    );

    // convolve.cpp
    pub fn Convolve(x: *mut i16, h: *mut i16, y: *mut i16, l: i16);

    // cor_h.cpp
    pub fn cor_h(h: *mut i16, sign: *mut i16, rr: *mut [i16; 40], o: *mut i32);

    // corrwght_tab.cpp
    pub static corrweight: [i16; 251];

    // d1035pf.cpp
    pub static dgray: [i16; 8];

    // div_s.cpp
    pub fn div_s(a: i16, b: i16) -> i16;

    // dtx_enc.cpp
    pub static lsp_init_data: [i16; 10];

    // gains_tbl.cpp
    pub static qua_gain_code: [i16; 99];
    pub static qua_gain_pitch: [i16; 16];

    // get_const_tbls.cpp
    pub fn get_const_tbls(t: *mut c_void);

    // gray_tbl.cpp
    pub static gray: [i16; 8];

    // grid_tbl.cpp
    pub static grid: [i16; 61];

    // inter_36_tab.cpp
    pub static inter_6: [i16; 25];

    // inv_sqrt_tbl.cpp
    pub static inv_sqrt_tbl: [i16; 49];

    // lag_wind_tab.cpp
    pub static lag_h: [i16; 10];
    pub static lag_l: [i16; 10];

    // log2_norm.cpp
    pub static table: [i16; 65];

    // log2_tbl.cpp
    pub static log2_tbl: [i16; 33];

    // lsp_lsf.cpp
    pub static slope: [i16; 64];

    // overflow_tbl.cpp
    pub static overflow_tbl: [i32; 32];

    // ph_disp_tab.cpp
    pub static ph_imp_low: [i16; 40];
    pub static ph_imp_low_MR795: [i16; 40];
    pub static ph_imp_mid: [i16; 40];
    pub static ph_imp_mid_MR795: [i16; 40];

    // pow2_tbl.cpp
    pub static pow2_tbl: [i16; 33];

    // pred_lt.cpp
    pub fn Pred_lt_3or6(exc: *mut i16, t0: i16, frac: i16, l: i16, flag3: i16, o: *mut i32);

    // q_plsf_3.cpp
    pub static mr515_3_lsf: [i16; 512];
    pub static mr795_1_lsf: [i16; 1536];
    pub static past_rq_init: [i16; 80];
    pub fn Test_Vq_subvec3(
        r: *mut i16,
        d: *const i16,
        wf: *mut i16,
        n: i16,
        half: i32,
        o: *mut i32,
    ) -> i16;
    pub fn Test_Vq_subvec4(r: *mut i16, d: *const i16, wf: *mut i16, n: i16, o: *mut i32) -> i16;

    // q_plsf_3_tbl.cpp
    pub static dico1_lsf_3: [i16; 768];
    pub static dico2_lsf_3: [i16; 1536];
    pub static dico3_lsf_3: [i16; 2048];
    pub static mean_lsf_3: [i16; 10];
    pub static pred_fac_3: [i16; 10];

    // q_plsf_5_tbl.cpp
    pub static dico1_lsf_5: [i16; 512];
    pub static dico2_lsf_5: [i16; 1024];
    pub static dico3_lsf_5: [i16; 1024];
    pub static dico4_lsf_5: [i16; 1024];
    pub static dico5_lsf_5: [i16; 256];
    pub static mean_lsf_5: [i16; 10];

    // qgain475.cpp
    pub static table_gain_MR475: [i16; 1024];

    // qgain795.cpp
    pub fn MR795_gain_quant(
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
        t: *mut c_void,
        o: *mut i32,
    );

    // qua_gain_tbl.cpp
    pub static table_gain_highrates: [i16; 512];
    pub static table_gain_lowrates: [i16; 256];

    // r_fft.cpp
    pub static ii_table: [i16; 6];
    pub static phs_tbl: [i16; 128];

    // s10_8pf.cpp
    pub fn search_10and8i40(
        nb_pulse: i16,
        step: i16,
        nb_tracks: i16,
        dn: *mut i16,
        rr: *mut [i16; 40],
        ipos: *mut i16,
        pos_max: *mut i16,
        codvec: *mut i16,
        o: *mut i32,
    );

    // sp_dec.cpp
    pub fn GSMDecodeFrameExit(state: *mut *mut c_void);
    pub fn GSMInitDecode(state: *mut *mut c_void, id: *mut i8) -> i16;
    pub fn Speech_Decode_Frame_reset(state: *mut c_void) -> i16;

    // sqrt_l_tbl.cpp
    pub static sqrt_l_tbl: [i16; 50];

    // syn_filt.cpp
    pub fn Syn_filt(a: *mut i16, x: *mut i16, y: *mut i16, lg: i16, mem: *mut i16, update: i16);

    // vad2.cpp
    pub static burstcount_table: [i16; 20];
    pub static ch_tbl_sh: [i16; 16];
    pub static hangover_table: [i16; 20];
    pub static vm_tbl: [i16; 90];
    pub static vm_threshold_table: [i16; 20];

    // window_tab.cpp
    pub static window_160_80: [i16; 240];
    pub static window_200_40: [i16; 240];
    pub static window_232_8: [i16; 240];
}

#[cfg(feature = "wb")]
unsafe extern "C" {
    // dec_gain2_amr_wb.cpp
    pub static cdown_unusable: [i16; 7];
    pub static cdown_usable: [i16; 7];
    pub static pdown_unusable: [i16; 7];
    pub static pdown_usable: [i16; 7];

    // homing_amr_wb_dec.cpp
    pub static dfh_M12k: [i16; 17];
    pub static dfh_M14k: [i16; 19];
    pub static dfh_M16k: [i16; 22];
    pub static dfh_M18k: [i16; 25];
    pub static dfh_M20k: [i16; 27];
    pub static dfh_M23k: [i16; 31];
    pub static dfh_M24k: [i16; 32];
    pub static dfh_M7k: [i16; 9];
    pub static dfh_M9k: [i16; 12];

    // low_pass_filt_7k.cpp
    pub static fir_7k: [i16; 31];

    // mime_io.cpp
    pub static sort_1265: [i16; 253];
    pub static sort_1425: [i16; 285];
    pub static sort_1585: [i16; 317];
    pub static sort_1825: [i16; 365];
    pub static sort_1985: [i16; 397];
    pub static sort_2305: [i16; 461];
    pub static sort_2385: [i16; 477];
    pub static sort_660: [i16; 132];
    pub static sort_885: [i16; 177];
    pub static sort_SID: [i16; 35];
    pub static toc_byte: [u8; 16];
    pub static unpacked_size: [i16; 16];
    pub static unused_size: [i16; 16];

    // oversamp_12k8_to_16k.cpp
    pub static fir_up: [i16; 96];

    // pvamrwb_math_op.cpp
    pub static Log2_norm_table: [i16; 33];

    // q_gain2_tab.cpp
    pub static t_qua_gain6b: [i16; 128];
    pub static t_qua_gain7b: [i16; 256];

    // qisf_ns_tab.cpp
    pub static dico1_isf_noise: [i16; 128];
    pub static dico2_isf_noise: [i16; 192];
    pub static dico3_isf_noise: [i16; 192];
    pub static dico4_isf_noise: [i16; 128];
    pub static dico5_isf_noise: [i16; 128];
    pub static mean_isf_noise: [i16; 16];

    // qpisf_2s_tab.cpp
    pub static dico1_isf: [i16; 2304];
    pub static dico21_isf: [i16; 192];
    pub static dico21_isf_36b: [i16; 640];
    pub static dico22_isf: [i16; 384];
    pub static dico22_isf_36b: [i16; 512];
    pub static dico23_isf: [i16; 384];
    pub static dico23_isf_36b: [i16; 448];
    pub static dico24_isf: [i16; 96];
    pub static dico25_isf: [i16; 128];
    pub static dico2_isf: [i16; 1792];
    pub static mean_isf: [i16; 16];

    // band_pass_6k_7k.cpp
    pub static fir_6k_7k: [i16; 30];

    // dec_gain2_amr_wb.cpp
    pub static pred: [i16; 4];

    // mime_io.cpp
    pub static packed_size: [i16; 16];

    // pred_lt4.cpp
    pub static inter4_2: [i16; 128];

    // pvamrwb_math_op.cpp
    pub static table_pow2: [i16; 33];

    // synthesis_amr_wb.cpp
    pub static HP_gain: [i16; 16];
}
