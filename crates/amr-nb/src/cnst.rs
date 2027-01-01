//! Shared codec constants (`cnst.h`) and the codec mode (`mode.h`).

/// LPC order.
pub(crate) const M: usize = 10;
/// LPC order + 1.
pub(crate) const MP1: usize = M + 1;
/// Samples per 20 ms frame (8 kHz).
pub const L_FRAME: usize = 160;
/// The PCM sample rate in Hz, of the encoder's input and the decoder's output.
pub const SAMPLE_RATE: u32 = 8000;
/// Samples per subframe.
pub(crate) const L_SUBFR: usize = 40;
/// Maximum pitch lag.
pub(crate) const PIT_MAX: usize = 143;
/// Length of the pitch interpolation filter + 1.
pub(crate) const L_INTERPOL: usize = 11;

/// AMR-NB codec mode (bit rate), TS 26.073 numbering (0..=7).
#[allow(clippy::upper_case_acronyms)] // the standard's names
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mode {
    /// 4.75 kbit/s
    MR475 = 0,
    /// 5.15 kbit/s
    MR515,
    /// 5.90 kbit/s
    MR59,
    /// 6.70 kbit/s
    MR67,
    /// 7.40 kbit/s
    MR74,
    /// 7.95 kbit/s
    MR795,
    /// 10.2 kbit/s
    MR102,
    /// 12.2 kbit/s
    MR122,
}

impl Mode {
    /// All modes, slowest first.
    pub const ALL: [Mode; 8] = [
        Mode::MR475,
        Mode::MR515,
        Mode::MR59,
        Mode::MR67,
        Mode::MR74,
        Mode::MR795,
        Mode::MR102,
        Mode::MR122,
    ];

    /// The mode with TS 26.073 number `n` (0..=7).
    #[must_use]
    pub fn from_index(n: usize) -> Option<Mode> {
        Self::ALL.get(n).copied()
    }

    /// The bit rate in bit/s, e.g. 12200 for [`Mode::MR122`]. To find the mode of a rate:
    /// `Mode::ALL.into_iter().find(|m| m.bit_rate() == 12200)`.
    #[must_use]
    pub fn bit_rate(self) -> u32 {
        self.bits() as u32 * 50 // frames per second
    }

    /// Serial bits in a speech frame of this mode.
    #[must_use]
    pub fn bits(self) -> usize {
        crate::tables::NUMOFBITS[self as usize] as usize
    }
}

/// Serial bits in a SID frame: its comfort-noise parameters (TS 26.101 table 3; the STI and
/// the mode indication that follow them in a packed frame are not serial bits).
pub const SID_BITS: usize = 35;

/// The codec's internal mode, TS 26.073 `enum Mode`: the speech modes and `MRDTX`, the used
/// mode of comfort-noise (SID) frames. Ordered as in C (the codec compares modes, e.g.
/// `mode <= MR74`).
#[allow(clippy::upper_case_acronyms)] // the standard's names
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum CodecMode {
    MR475 = 0,
    MR515,
    MR59,
    MR67,
    MR74,
    MR795,
    MR102,
    MR122,
    MRDTX,
}

impl CodecMode {
    /// Bits per parameter (`bitno_ptr[mode]`).
    pub(crate) fn bitno(self) -> &'static [i16] {
        use crate::tables::*;
        match self {
            Self::MR475 => &BITNO_MR475,
            Self::MR515 => &BITNO_MR515,
            Self::MR59 => &BITNO_MR59,
            Self::MR67 => &BITNO_MR67,
            Self::MR74 => &BITNO_MR74,
            Self::MR795 => &BITNO_MR795,
            Self::MR102 => &BITNO_MR102,
            Self::MR122 => &BITNO_MR122,
            Self::MRDTX => &BITNO_MRDTX,
        }
    }

    /// All modes in discriminant order: `ALL[i]` is mode `i` (speech modes are `ALL[..8]`).
    pub(crate) const ALL: [CodecMode; 9] = [
        CodecMode::MR475,
        CodecMode::MR515,
        CodecMode::MR59,
        CodecMode::MR67,
        CodecMode::MR74,
        CodecMode::MR795,
        CodecMode::MR102,
        CodecMode::MR122,
        CodecMode::MRDTX,
    ];
}

/// Serial bits per frame (the largest mode, MR122, uses all 244).
pub const MAX_SERIAL_SIZE: usize = 244;

/// Receive frame type (TS 26.073 `enum RXFrameType`): how the channel delivered the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum RxFrameType {
    /// Speech frame received correctly.
    SpeechGood = 0,
    /// Speech frame with possible bit errors.
    SpeechDegraded,
    /// Onset: first speech frame after DTX (no speech parameters).
    Onset,
    /// Speech frame with errors (concealed).
    SpeechBad,
    /// First SID frame of a DTX period.
    SidFirst,
    /// SID update with comfort-noise parameters.
    SidUpdate,
    /// Corrupted SID frame.
    SidBad,
    /// Nothing received (DTX pause or frame loss).
    NoData,
}

impl From<Mode> for CodecMode {
    fn from(m: Mode) -> Self {
        CodecMode::ALL[m as usize]
    }
}

/// `L_FRAME / 2`.
pub(crate) const L_FRAME_BY2: usize = L_FRAME / 2;
/// Parameters of a 12.2 kbit/s frame, the most.
pub(crate) const MAX_PRM_SIZE: usize = 57;
/// Pitch-sharpening limits.
pub(crate) const SHARPMAX: i16 = 13017;
pub(crate) const SHARPMIN: i16 = 0;
/// Every sample of an encoder homing frame.
pub(crate) const EHF: i16 = 0x0008;
