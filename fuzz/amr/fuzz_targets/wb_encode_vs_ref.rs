//! AMR-WB encoder differential: the Rust `amr_wb::Encoder` against the TS 26.173 reference
//! encoder (`ref26173_sys::Encoder`, its `coder.c` frame loop with homing and `Write_serial`'s
//! frame types), frame by frame, on arbitrary PCM and synthetic signals. Input: one byte of
//! flags (bit 0: DTX; bits 1..=3: the repeats - 1; bits 4..=7: the right shift), then the
//! segments of `pcm.rs` (mode `% 9`). The TX frame type and the serial bits must be equal; any
//! difference is a crash.
#![no_main]

mod pcm;

use amr_wb::{Dtx, Encoder, L_FRAME, Mode, RxFrameType, SID_BITS};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&flags, body)) = data.split_first() else {
        return;
    };
    let dtx = flags & 1 != 0;
    let mut rust = Encoder::new(if dtx { Dtx::On } else { Dtx::Off });
    let mut c = ref26173_sys::Encoder::new(dtx);
    let mut want = [0i16; 480];
    let mut i = 0;
    let (reps, shift) = (1 + usize::from(flags >> 1 & 7), flags >> 4);
    pcm::frames(body, reps, shift, |m, pcm: &[i16; L_FRAME]| {
        let m = m % 9;
        let w = c.encode(i16::from(m), pcm, &mut want);
        let f = rust.encode(Mode::ALL[usize::from(m)], pcm);
        let (tx, n) = match f.frame_type {
            RxFrameType::SpeechGood => (0, f.mode.bits()),
            RxFrameType::SidFirst => (1, SID_BITS),
            RxFrameType::SidUpdate => (2, SID_BITS),
            _ => (3, SID_BITS),
        };
        let got: Vec<i16> = [0x6b21, tx, i16::from(m)]
            .into_iter()
            .chain(f.bits[..n].iter().map(|&b| if b != 0 { 127 } else { -127 }))
            .collect();
        assert_eq!(got[..], want[..w], "frame {i}: mode {m}");
        i += 1;
        true
    });
});
