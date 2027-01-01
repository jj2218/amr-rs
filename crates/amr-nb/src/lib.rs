//! AMR-NB speech codec in pure Rust (Adaptive Multi-Rate narrowband, `.amr`): encoder and decoder,
//! DTX, RFC 4867 files and RTP; bit-exact with 3GPP TS 26.073; `no_std`.
//!
//! **Which crate:** `amr-nb` for 8 kHz AMR (`.amr`, magic `#!AMR\n`, MP4 sample entry `samr`),
//! `amr-wb` for 16 kHz AMR-WB (`.awb`, magic `#!AMR-WB\n`, `sawb`). Their APIs are alike.
//!
//! Bit-exact on the official 3GPP TS 26.074 test vectors (linear, A-law, µ-law, bit and
//! frame synchronisation) and differentially tested against the TS 26.073 reference C. Ported
//! from opencore-amr 0.1.6 (Apache-2.0); see NOTICE.
//!
//! Audio is 8 kHz, 16-bit mono PCM in frames of 160 samples (20 ms). The [`Encoder`] turns a
//! frame into an [`rfc4867::Frame`] (frame type, mode and serial bits); the [`Decoder`] turns
//! one back into PCM; [`rfc4867`] converts frames to and from bytes. Audio at another rate must be
//! resampled to [`SAMPLE_RATE`] first (e.g. crate `sample-rate`), stereo mixed to mono.
//!
//! `no_std` (with `alloc`) without the default feature `std`, which adds the run-time AVX2
//! detection on x86-64; the output is the same.
//!
//! ```
//! use amr_nb::{Decoder, Dtx, Encoder, L_FRAME, Mode, rfc4867};
//!
//! // Encode one second of a 440 Hz tone at 12.2 kbit/s and store it as an `.amr` file.
//! let pcm: Vec<i16> = (0..8000)
//!     .map(|n| (8000.0 * (n as f64 * 440.0 * std::f64::consts::TAU / 8000.0).sin()) as i16)
//!     .collect();
//! let mut enc = Encoder::new(Dtx::Off);
//! let frames: Vec<rfc4867::Frame> = pcm.as_chunks::<L_FRAME>().0.iter()
//!     .map(|frame| enc.encode(Mode::MR122, frame))
//!     .collect();
//! let file = rfc4867::write_storage(&frames)?;
//! assert_eq!(file.len(), 6 + 50 * 32); // magic, then 32 octets per 12.2 kbit/s frame
//!
//! // Read it back and decode.
//! let mut dec = Decoder::new();
//! let mut out = Vec::new();
//! for frame in rfc4867::read_storage(&file)? {
//!     // A damaged frame is concealed like a lost one (`?` would lose the audio before it) and
//!     // reported: reading goes on at the next frames that fit.
//!     let frame = frame.unwrap_or_else(|e| {
//!         eprintln!("{e}");
//!         rfc4867::Frame::no_data()
//!     });
//!     let mut samples = [0i16; L_FRAME];
//!     dec.decode_frame(&frame, &mut samples);
//!     out.extend_from_slice(&samples);
//! }
//! assert_eq!(out.len(), pcm.len());
//! # Ok::<(), rfc4867::Error>(())
//! ```
#![cfg_attr(not(test), no_std)]

extern crate alloc;
#[cfg(feature = "std")]
extern crate std;

mod basic_op;
mod cnst;
mod math;

// Codec modules, ported from opencore.
mod decoder;
mod dtx;
mod encoder;
mod excitation;
mod gains;
mod lpc;
mod post;
mod simd;
// Stage timers: public only in `--cfg codec_stages` builds (`BENCH=stages just bench`).
#[cfg(codec_stages)]
#[doc(hidden)]
pub mod stages;
#[cfg(not(codec_stages))]
#[allow(dead_code)] // the names and `take` are read only by the stages bench
mod stages;
mod tables;

pub mod rfc4867;

pub use cnst::{L_FRAME, MAX_SERIAL_SIZE, Mode, RxFrameType, SAMPLE_RATE, SID_BITS};
pub use decoder::Decoder;
pub use encoder::{Dtx, Encoder};

#[cfg(test)]
mod testutil;

/// The README's example compiles and runs.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctest;
