//! Inputs outside the 3GPP vectors' reach must not panic or diverge: serial bits other than
//! 0/1 (the decoder and the RFC 4867 writer read any non-zero value as a 1 bit, as the C's
//! `Serial_parm`) and periodic input near PIT_MAX (231 at 12.8 kHz: periods ~289 at 16 kHz).
use amr_wb::rfc4867::{Frame, read_storage, write_storage};
use amr_wb::{Decoder, Dtx, Encoder, L_FRAME, MAX_SERIAL_SIZE, Mode, RxFrameType};

const ODD: [i16; 6] = [-1, 2, 3, 127, i16::MIN, i16::MAX];

#[test]
fn serial_bits_other_than_zero_read_as_one() {
    for mode in Mode::ALL {
        let (mut a, mut b) = (Decoder::new(), Decoder::new());
        let (mut pa, mut pb) = ([0i16; L_FRAME], [0i16; L_FRAME]);
        for i in 0..20usize {
            let raw: [i16; MAX_SERIAL_SIZE] = std::array::from_fn(|k| {
                if (k * 7 + i).is_multiple_of(3) {
                    0
                } else {
                    ODD[(k + i) % ODD.len()]
                }
            });
            let clean = raw.map(|v| (v != 0) as i16);
            a.decode(RxFrameType::SpeechGood, mode, &raw, &mut pa);
            b.decode(RxFrameType::SpeechGood, mode, &clean, &mut pb);
            assert_eq!(pa, pb, "{mode:?}, frame {i}");
        }
    }
}

#[test]
fn writer_packs_bits_as_the_decoder_reads_them() {
    for (frame_type, mode) in [
        (RxFrameType::SpeechGood, Mode::MD2385),
        (RxFrameType::SidUpdate, Mode::MD66),
    ] {
        let mut f = Frame::no_data();
        f.frame_type = frame_type;
        f.mode = mode;
        f.bits = std::array::from_fn(|k| [1, 0, ODD[(k / 3) % ODD.len()]][k % 3]);
        let file = write_storage(std::slice::from_ref(&f)).unwrap();
        let back = read_storage(&file).unwrap().next().unwrap().unwrap();
        let n = if frame_type == RxFrameType::SidUpdate {
            amr_wb::SID_BITS
        } else {
            mode.bits()
        };
        let want: Vec<i16> = f.bits[..n].iter().map(|&v| (v != 0) as i16).collect();
        assert_eq!(back.bits[..n], want[..], "{frame_type:?}");
    }
}

#[test]
fn pulse_trains_near_pit_max_encode_in_every_mode() {
    for mode in Mode::ALL {
        for period in 286..=292 {
            for dtx in [Dtx::Off, Dtx::On] {
                let mut enc = Encoder::new(dtx);
                for f in 0..30 {
                    let pcm = std::array::from_fn(|i| {
                        if (f * L_FRAME + i).is_multiple_of(period) {
                            30000
                        } else {
                            0
                        }
                    });
                    enc.encode(mode, &pcm);
                }
            }
        }
    }
}

/// The public types move and share across threads and need no pinning: losing an auto trait
/// (a `Rc` or raw pointer inside) would break users, so it fails here first.
#[test]
fn public_types_are_send_sync_unpin() {
    fn ok<T: Send + Sync + Unpin>() {}
    ok::<Encoder>();
    ok::<Decoder>();
    ok::<Frame>();
    ok::<amr_wb::rfc4867::Error>();
    ok::<(Mode, RxFrameType, Dtx, amr_wb::rfc4867::Packing)>();
}
