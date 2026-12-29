//! Decoder differential: the Rust decoder against the TS 26.073 reference decoder
//! (`Speech_Decode_Frame`, as its `decoder.c` drives it, from `ref26073-sys`), frame by frame.
//! Input per frame: one byte (RX frame type `% 8` of the eight, mode `>> 3 % 8`) and 31 bytes
//! of serial bits (244 used). Every frame type is reachable, bad and NO_DATA frames included;
//! any PCM difference is a crash.
//!
//! The reference's homing is in `decoder.c`, outside `Speech_Decode_Frame`: comparing stops at
//! the first frame that would home a freshly reset Rust decoder (output 160 × 0x0008).
#![no_main]

use amr_nb::{Decoder, L_FRAME, MAX_SERIAL_SIZE, Mode, RxFrameType};
use libfuzzer_sys::fuzz_target;

const TYPES: [RxFrameType; 8] = [
    RxFrameType::SpeechGood,
    RxFrameType::SpeechDegraded,
    RxFrameType::Onset,
    RxFrameType::SpeechBad,
    RxFrameType::SidFirst,
    RxFrameType::SidUpdate,
    RxFrameType::SidBad,
    RxFrameType::NoData,
];

fuzz_target!(|data: &[u8]| {
    // (a NO_DATA frame takes the previous mode: MR475 at first in both, `ref26073_sys::Decoder`)
    let mut c = ref26073_sys::Decoder::new();
    let mut rust = Decoder::new();
    for (i, chunk) in data.as_chunks::<32>().0.iter().enumerate() {
        let ft = TYPES[usize::from(chunk[0] % 8)];
        let mode = Mode::ALL[usize::from(chunk[0] >> 3 & 7)];
        let bits: [i16; MAX_SERIAL_SIZE] =
            std::array::from_fn(|k| i16::from(chunk[1 + k / 8] >> (k % 8) & 1));
        let mut probe = [0i16; L_FRAME];
        Decoder::new().decode(ft, mode, &bits, &mut probe);
        if probe == [0x0008; L_FRAME] {
            break; // a homing frame: decoder.c would reset the reference
        }
        let mut r = [0i16; L_FRAME];
        rust.decode(ft, mode, &bits, &mut r);
        let mut cpcm = [0i16; L_FRAME];
        c.decode(ft as i32, mode as i32, &bits, &mut cpcm);
        assert_eq!(r, cpcm, "frame {i}: {ft:?} {mode:?}");
    }
});
