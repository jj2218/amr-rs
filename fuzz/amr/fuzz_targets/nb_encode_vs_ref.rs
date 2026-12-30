//! Encoder differential: the Rust encoder against the TS 26.073 reference encoder
//! (`Speech_Encode_Frame` + `sid_sync`, as its `coder.c` drives them, from `ref26073-sys`),
//! frame by frame, on arbitrary PCM and synthetic signals. Input: one byte of flags (bits 0..=1:
//! DTX off, with VAD1, with VAD2, off; bits 2..=4: the repeats - 1, bits 5..=7: half the right
//! shift), then the segments of `pcm.rs` (mode `% 8`). The TX frame type and the serial bits must
//! be equal; any difference is a crash.
//!
//! The reference's homing is in `coder.c`, outside the functions called here: comparing stops
//! after the first encoder homing frame (160 × 0x0008), where the Rust encoder resets.
#![no_main]

mod pcm;

use amr_nb::{Dtx, Encoder, L_FRAME, Mode, RxFrameType};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&flags, body)) = data.split_first() else {
        return;
    };
    let (dtx, c_dtx) = match flags & 3 {
        1 => (Dtx::Vad1, ref26073_sys::Dtx::Vad1),
        2 => (Dtx::Vad2, ref26073_sys::Dtx::Vad2),
        _ => (Dtx::Off, ref26073_sys::Dtx::Off),
    };
    let mut c = ref26073_sys::Encoder::new(c_dtx);
    let mut rust = Encoder::new(dtx);
    let mut i = 0;
    let (reps, shift) = (1 + usize::from(flags >> 2 & 7), flags >> 5 << 1);
    pcm::frames(body, reps, shift, |m, pcm: &[i16; L_FRAME]| {
        let mode = Mode::ALL[usize::from(m % 8)];
        let r = rust.encode(mode, pcm);
        let (tx, serial) = c.encode(mode as i32, pcm);
        let rtx = match r.frame_type {
            RxFrameType::SpeechGood => 0,
            RxFrameType::SidFirst => 1,
            RxFrameType::SidUpdate => 2,
            _ => 3,
        };
        assert_eq!((rtx, r.bits), (tx, serial), "frame {i}: {mode:?} {dtx:?}");
        i += 1;
        *pcm != [0x0008; L_FRAME] // the Rust encoder homes here; coder.c would reset the reference
    });
});
