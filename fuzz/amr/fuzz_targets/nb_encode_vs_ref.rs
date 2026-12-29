//! Encoder differential: the Rust encoder against the TS 26.073 reference encoder
//! (`Speech_Encode_Frame` + `sid_sync`, as its `coder.c` drives them, from `ref26073-sys`),
//! frame by frame, on arbitrary PCM. Input: one byte of flags (bit 0: DTX with VAD1), then per
//! frame one mode byte (`% 8`) and 160 little-endian samples. The TX frame type and the
//! serial bits must be equal; any difference is a crash.
//!
//! The reference's homing is in `coder.c`, outside the functions called here: comparing stops
//! after the first encoder homing frame (160 × 0x0008), where the Rust encoder resets.
#![no_main]

use amr_nb::{Dtx, Encoder, L_FRAME, Mode, RxFrameType};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&flags, frames)) = data.split_first() else {
        return;
    };
    let dtx = flags & 1 != 0;
    let mut c = ref26073_sys::Encoder::new(dtx);
    let mut rust = Encoder::new(if dtx { Dtx::Vad1 } else { Dtx::Off });
    for (i, chunk) in frames
        .as_chunks::<{ 1 + 2 * L_FRAME }>()
        .0
        .iter()
        .enumerate()
    {
        let mode = Mode::ALL[usize::from(chunk[0] % 8)];
        let pcm: [i16; L_FRAME] =
            std::array::from_fn(|k| i16::from_le_bytes([chunk[1 + 2 * k], chunk[2 + 2 * k]]));
        let r = rust.encode(mode, &pcm);
        let (tx, serial) = c.encode(mode as i32, &pcm);
        let rtx = match r.frame_type {
            RxFrameType::SpeechGood => 0,
            RxFrameType::SidFirst => 1,
            RxFrameType::SidUpdate => 2,
            _ => 3,
        };
        assert_eq!((rtx, r.bits), (tx, serial), "frame {i}: {mode:?}");
        if pcm == [0x0008; L_FRAME] {
            break; // the Rust encoder homes here; coder.c would reset the reference
        }
    }
});
