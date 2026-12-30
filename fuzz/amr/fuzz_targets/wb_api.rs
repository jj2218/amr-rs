//! The amr-wb public API on arbitrary input, without the C: no panic. Input: one selector byte,
//! then the body. Selector % 3:
//! - 0, the decoder on raw serial bits: per frame one byte (RX frame type `% 8`, mode `>> 3 % 9`),
//!   the two `i16` values that stand for a 0 and a 1 bit beside 0 and 1 themselves, and 120 bytes
//!   of 2-bit choices among the four. Decoding the values as they are and as the documented 0 or 1
//!   (`!= 0`) gives the same samples.
//! - 1, the encoder on the segments of `pcm.rs` (raw samples, pulse trains, squares, ...), any DTX
//!   setting; its frames decode.
//! - 2, the `rfc4867` readers on the body as a file and as both RTP packings; what they accept
//!   decodes.
#![no_main]

mod pcm;

use amr_wb::rfc4867::{Frame, Packing, STORAGE_MAGIC, read_rtp, read_storage};
use amr_wb::{Decoder, Dtx, Encoder, L_FRAME, MAX_SERIAL_SIZE, Mode, RxFrameType};
use libfuzzer_sys::fuzz_target;

const TYPES: [RxFrameType; 8] = [
    RxFrameType::SpeechGood,
    RxFrameType::SpeechProbablyDegraded,
    RxFrameType::SpeechLost,
    RxFrameType::SpeechBad,
    RxFrameType::SidFirst,
    RxFrameType::SidUpdate,
    RxFrameType::SidBad,
    RxFrameType::NoData,
];

fn decode_all(frames: impl IntoIterator<Item = Frame>) {
    let mut dec = Decoder::new();
    let mut pcm = [0i16; L_FRAME];
    for f in frames {
        dec.decode(f.frame_type, f.mode, &f.bits, &mut pcm);
    }
}

fn raw_bits(body: &[u8]) {
    let (mut raw, mut clean) = (Decoder::new(), Decoder::new());
    let (mut a, mut b) = ([0i16; L_FRAME], [0i16; L_FRAME]);
    for (i, chunk) in body.as_chunks::<{ 5 + 120 }>().0.iter().enumerate() {
        let ft = TYPES[usize::from(chunk[0] % 8)];
        let mode = Mode::ALL[usize::from(chunk[0] >> 3) % Mode::ALL.len()];
        let v = |k: usize| i16::from_le_bytes([chunk[k], chunk[k + 1]]);
        let values = [0, 1, v(1), v(3)];
        let bits: [i16; MAX_SERIAL_SIZE] =
            std::array::from_fn(|k| values[usize::from(chunk[5 + k / 4] >> (k % 4 * 2) & 3)]);
        raw.decode(ft, mode, &bits, &mut a);
        clean.decode(ft, mode, &bits.map(|b| i16::from(b != 0)), &mut b);
        assert_eq!(a, b, "frame {i}: {ft:?} {mode:?}");
    }
}

fuzz_target!(|data: &[u8]| {
    let Some((&sel, body)) = data.split_first() else {
        return;
    };
    match sel % 3 {
        0 => raw_bits(body),
        1 => {
            let dtx = [Dtx::Off, Dtx::On];
            let mut enc = Encoder::new(dtx[usize::from(sel / 3) % dtx.len()]);
            let mut dec = Decoder::new();
            let mut out = [0i16; L_FRAME];
            pcm::frames(body, 1, 0, |m, pcm| {
                let f = enc.encode(Mode::ALL[usize::from(m) % Mode::ALL.len()], pcm);
                dec.decode(f.frame_type, f.mode, &f.bits, &mut out);
                true
            });
        }
        _ => {
            let file = [STORAGE_MAGIC.as_slice(), body].concat();
            decode_all(read_storage(&file).unwrap().filter_map(Result::ok));
            for p in [Packing::OctetAligned, Packing::BandwidthEfficient] {
                if let Ok((_, frames)) = read_rtp(body, p) {
                    decode_all(frames);
                }
            }
        }
    }
});
