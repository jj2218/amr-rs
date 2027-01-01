//! Codec constants (`pvamrwbdecoder_cnst.h`, `dtx.h`), the codec mode and the RX frame type.

/// Samples per 12.8 kHz frame.
pub(crate) const L_FRAME12K8: usize = 256;
/// Samples per 16 kHz subframe.
pub(crate) const L_SUBFR16K: usize = 80;
/// Samples per 12.8 kHz subframe.
pub(crate) const L_SUBFR: usize = 64;
pub(crate) const NB_SUBFR: usize = 4;
/// LPC order (12.8 kHz).
pub(crate) const M: usize = 16;
/// LPC order of the 16 kHz high band.
pub(crate) const M16K: usize = 20;
pub(crate) const PIT_SHARP: i16 = 27853;
pub(crate) const PIT_MIN: i16 = 34;
pub(crate) const PIT_FR2: i16 = 128;
pub(crate) const PIT_FR1_9B: i16 = 160;
pub(crate) const PIT_FR1_8B: i16 = 92;
pub(crate) const PIT_MAX: usize = 231;
pub(crate) const L_INTERPOL: usize = 16 + 1;
pub(crate) const PREEMPH_FAC: i16 = 22282;
pub(crate) const Q_MAX: i16 = 8;
pub(crate) const RANDOM_INITSEED: i16 = 21845;
pub(crate) const L_MEANBUF: usize = 3;
/// Encoder homing frame pattern, the decoder's output for a decoder homing frame.
pub(crate) const EHF_MASK: i16 = 0x0008;
pub(crate) const ISF_GAP: i16 = 128;

/// Bits per frame per mode (`AMR_WB_COMPRESSED`, `nb_of_bits`): modes 0..=8, then SID.
pub(crate) const NBBITS_7K: i16 = 132;
pub(crate) const NBBITS_9K: i16 = 177;
pub(crate) const NBBITS_12K: i16 = 253;
pub(crate) const NBBITS_14K: i16 = 285;
pub(crate) const NBBITS_16K: i16 = 317;
pub(crate) const NBBITS_18K: i16 = 365;
pub(crate) const NBBITS_20K: i16 = 397;
pub(crate) const NBBITS_23K: i16 = 461;
pub(crate) const NBBITS_24K: i16 = 477;

/// Serial bits of the ISF indices (6.60 and the other rates).
pub(crate) const ISF_BITS_36: [usize; 5] = [8, 8, 7, 7, 6];
pub(crate) const ISF_BITS_46: [usize; 7] = [8, 8, 6, 7, 7, 5, 5];
/// Serial bits of a SID frame's ISF indices.
pub(crate) const ISF_BITS_SID: [usize; 5] = [6, 6, 6, 5, 5];

/// The 4-track codebook of an `nb_bits` frame (8.85 kbit/s and up): its size in bits, and the
/// serial bits of its indices.
pub(crate) fn codebook_4t(nb_bits: i16) -> (i16, &'static [usize]) {
    match nb_bits {
        NBBITS_9K => (20, &[5; 4]),
        NBBITS_12K => (36, &[9; 4]),
        NBBITS_14K => (44, &[13, 13, 9, 9]),
        NBBITS_16K => (52, &[13; 4]),
        NBBITS_18K => (64, &[2, 2, 2, 2, 14, 14, 14, 14]),
        NBBITS_20K => (72, &[10, 10, 2, 2, 10, 10, 14, 14]),
        _ => (88, &[11; 8]),
    }
}

/// The lowest of the 16 lags a relative lag index can give around `t0`.
pub(crate) fn lag_range_start(t0: i16) -> i16 {
    (t0 - 8).clamp(PIT_MIN, PIT_MAX as i16 - 15)
}

/// Samples per 20 ms output frame (16 kHz).
pub const L_FRAME: usize = 320;
/// The PCM sample rate in Hz, of the encoder's input and the decoder's output.
pub const SAMPLE_RATE: u32 = 16_000;
/// The most serial bits a frame carries (23.85 kbit/s).
pub const MAX_SERIAL_SIZE: usize = 477;

/// AMR-WB codec mode (bit rate), TS 26.173 numbering (0..=8; 9 is SID).
#[allow(clippy::upper_case_acronyms)] // the standard's names
#[repr(i16)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mode {
    /// 6.60 kbit/s
    MD66 = 0,
    /// 8.85 kbit/s
    MD885,
    /// 12.65 kbit/s
    MD1265,
    /// 14.25 kbit/s
    MD1425,
    /// 15.85 kbit/s
    MD1585,
    /// 18.25 kbit/s
    MD1825,
    /// 19.85 kbit/s
    MD1985,
    /// 23.05 kbit/s
    MD2305,
    /// 23.85 kbit/s
    MD2385,
}

impl Mode {
    /// All modes, slowest first.
    pub const ALL: [Mode; 9] = [
        Mode::MD66,
        Mode::MD885,
        Mode::MD1265,
        Mode::MD1425,
        Mode::MD1585,
        Mode::MD1825,
        Mode::MD1985,
        Mode::MD2305,
        Mode::MD2385,
    ];

    /// The mode with TS 26.173 number `n` (0..=8).
    #[must_use]
    pub fn from_index(n: usize) -> Option<Mode> {
        Self::ALL.get(n).copied()
    }

    /// The bit rate in bit/s, e.g. 12650 for [`Mode::MD1265`]. To find the mode of a rate:
    /// `Mode::ALL.into_iter().find(|m| m.bit_rate() == 12650)`.
    #[must_use]
    pub fn bit_rate(self) -> u32 {
        self.bits() as u32 * 50 // frames per second
    }

    /// Serial bits in a speech frame of this mode.
    #[must_use]
    pub fn bits(self) -> usize {
        crate::tables::AMR_WB_COMPRESSED[self as usize] as usize
    }
}

/// Serial bits in a SID frame.
pub const SID_BITS: usize = 35;

/// Received frame type (TS 26.173 `RX_*`, `dtx.h`), as given to the decoder.
#[repr(i16)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RxFrameType {
    /// Speech frame received correctly.
    SpeechGood = 0,
    /// Speech frame with possible bit errors (decoded, its gains concealed).
    SpeechProbablyDegraded,
    /// Speech frame lost (concealed; the mode is the previous one).
    SpeechLost,
    /// Speech frame with errors (concealed).
    SpeechBad,
    /// First SID frame of a DTX period.
    SidFirst,
    /// SID update with comfort-noise parameters.
    SidUpdate,
    /// Corrupted SID frame.
    SidBad,
    /// Nothing received (DTX pause; the mode is the previous one). See the crate docs for the
    /// one deliberate difference from TS 26.173 here.
    NoData,
}
