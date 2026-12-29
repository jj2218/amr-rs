//! Inputs outside the 3GPP vectors' reach must not panic: periodic input near PIT_MAX (the
//! closed-loop lag reaches 144, where the C reads `corrweight[-1]`) and serial bits other
//! than 0/1 passed to the low-level decoder.
use amr_nb::rfc4867::{Frame, read_storage, write_storage};
use amr_nb::{Decoder, Dtx, Encoder, L_FRAME, MAX_SERIAL_SIZE, Mode, RxFrameType};

/// `n` frames of a pulse train: `amp` every `period` samples.
fn pulses(period: usize, amp: i16, n: usize) -> Vec<[i16; L_FRAME]> {
    (0..n)
        .map(|f| {
            std::array::from_fn(|i| {
                if (f * L_FRAME + i).is_multiple_of(period) {
                    amp
                } else {
                    0
                }
            })
        })
        .collect()
}

#[test]
fn pulse_train_at_pit_max_encodes() {
    // MR102, period 143, amplitude 30000: the 2026-12-06 review's panic (pitch_ol.rs index -1).
    let mut enc = Encoder::new(Dtx::Off);
    for f in &pulses(143, 30000, 100) {
        enc.encode(Mode::MR102, f);
    }
}

#[test]
fn pulse_trains_near_pit_max_encode_in_every_mode() {
    for mode in Mode::ALL {
        for period in 140..=146 {
            for dtx in [Dtx::Off, Dtx::Vad1, Dtx::Vad2] {
                let mut enc = Encoder::new(dtx);
                for f in &pulses(period, 30000, 40) {
                    enc.encode(mode, f);
                }
            }
        }
    }
}

#[test]
fn serial_bits_other_than_one_read_as_zero() {
    // The C's `Bin2int` adds 1 only for BIT_1: any other value is a 0 bit.
    let odd = [-1i16, 2, 3, 127, i16::MIN, i16::MAX];
    for mode in Mode::ALL {
        let (mut a, mut b) = (Decoder::new(), Decoder::new());
        let (mut pa, mut pb) = ([0i16; L_FRAME], [0i16; L_FRAME]);
        for i in 0..20usize {
            let raw: [i16; MAX_SERIAL_SIZE] = std::array::from_fn(|k| {
                if (k * 7 + i).is_multiple_of(3) {
                    1
                } else {
                    odd[(k + i) % odd.len()]
                }
            });
            let clean = raw.map(|v| (v == 1) as i16);
            a.decode(RxFrameType::SpeechGood, mode, &raw, &mut pa);
            b.decode(RxFrameType::SpeechGood, mode, &clean, &mut pb);
            assert_eq!(pa, pb, "{mode:?}, frame {i}");
        }
    }
}

#[test]
fn writer_packs_bits_as_the_decoder_reads_them() {
    let mut f = Frame::no_data();
    f.frame_type = RxFrameType::SpeechGood;
    f.mode = Mode::MR122;
    f.bits = std::array::from_fn(|k| [1, 3, -1, 0][k % 4]);
    let file = write_storage(std::slice::from_ref(&f)).unwrap();
    let back = read_storage(&file).unwrap().next().unwrap().unwrap();
    let n = Mode::MR122.bits();
    let want: Vec<i16> = f.bits[..n].iter().map(|&v| (v == 1) as i16).collect();
    assert_eq!(back.bits[..n], want[..]);
}

/// The public types move and share across threads and need no pinning: losing an auto trait
/// (a `Rc` or raw pointer inside) would break users, so it fails here first.
#[test]
fn public_types_are_send_sync_unpin() {
    fn ok<T: Send + Sync + Unpin>() {}
    ok::<Encoder>();
    ok::<Decoder>();
    ok::<Frame>();
    ok::<amr_nb::rfc4867::Error>();
    ok::<(Mode, RxFrameType, Dtx, amr_nb::rfc4867::Packing)>();
}
