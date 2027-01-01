# Changelog

One section per release, newest first. The release commit in the repository carries the
section of each crate it releases.

## 0.2.8 (2027-01-01)
The output is unchanged, bit for bit.

Added
- `SAMPLE_RATE`, `Mode::bit_rate` (bit/s), `rfc4867::MAX_FRAME_LEN`.
- `rfc4867::read_storage` reads files joined end to end (`cat`); it took the second file's magic
  for a frame, and what followed for noise.

Changed
- `rfc4867::read_storage` goes on after damage: a frame of unknown type ended the file, so one wrong
  octet could lose the rest of a recording. It still gives the error, then the next frames that fit.
  Undamaged files, files cut short and `read_frames` read as before.
- The documentation's decoding loop conceals an unreadable frame like a lost one. With the earlier
  one (`frame?`), a file cut short gave an error and no audio: **check code copied from it.**
- README and documentation: which of `amr-nb` and `amr-wb` reads what, lost packets, RTP packing,
  other sample rates.
- The decoder runs ~11% fewer instructions (the fixed-point overflow flag is gone).

## 0.2.7 (2026-12-31)
The output is unchanged, bit for bit.

Added
- `rfc4867::read_frames` and `write_frames`: frames without the `.amr` file's magic, as 3GP and
  MP4 samples carry them; `rfc4867::frame_len`: a frame's size from its header octet.
- `Decoder::decode_frame`: decodes an `rfc4867::Frame`.

## 0.2.6 (2026-12-30)
The output is unchanged, bit for bit, and with the default features so is the speed.

Added
- `no_std` (with `alloc`): `default-features = false`. The default feature `std` adds the run-time
  AVX2 detection on x86-64; without it, AVX2 is used where the build enables it.
  A dependency that already says `default-features = false` (it did nothing before) loses that
  detection, so speed on x86-64: enable `std` there.

## 0.2.5 (2026-12-29)
Fixed
- The output differed from TS 26.073 in four rare cases, where the port had opencore-amr's
  arithmetic instead of the reference's; the 3GPP test vectors reach none of them:
  - Decoder: after more than 164 s of steady sound, the smoothing of the code gain was lost at
    the next change of sound (4.75 to 6.7 and 10.2 kbit/s).
  - Encoder: a few steady tones together (prediction coefficients of 8.0 and more).
  - Encoder: loud sound in two bands with an empty gap between them (taken for a resonance).
  - Encoder at 4.75 kbit/s: some full-scale square waves (another gain index).

  Streams made by earlier versions stay valid, and either side works with any other version.
- An LSF weight was off by 8 at one exact distance; no input is known where that changes the
  output.

Added
- `Hash` for `RxFrameType`, `Dtx`, `Frame`, `Packing` and `Error`; `#[must_use]` where
  ignoring the result is a mistake.
- The crate ships the tests that need no C code.

## 0.2.4 (2026-12-09)
Fixed
- On 32-bit x86 without SSE2 (x87 floats) the encoder's output differed from every other
  target: a float floor in the codebook-gain averaging is no floor at x87's 80-bit
  precision. That step now takes the C's integer form there; the output is the same on
  every target (i586 tested equal to x86-64).

## 0.2.3 (2026-12-06)
Fixed
- The encoder panicked at 10.2 kbit/s on strongly periodic input (a pulse train with a period
  near 143 samples): the closed-loop pitch lag can reach 144, where the C reads one element
  before its weighting table (undefined). That lag now takes the table's first weight; every
  other weight, and the 3GPP test vectors, are unchanged.
- `Decoder::decode` panicked on serial bits other than 0 and 1. Any value other than 1 now
  reads as 0, as the C's `Bin2int` does, so the output matches the reference for any input.
- `rfc4867::write_storage`/`write_rtp` pack a bit as the decoder reads it (only 1 is a 1 bit;
  they took the lowest bit, so 3 was written as 1).

## 0.2.2 (2026-11-21)
Fixed
- `cargo test` from the published crate: the tests against the C references (dev-only, not
  published) are compiled out there, so the crate's own tests, doc tests included, pass
  (0.2.1's failed to compile).
- The README example compiles and runs (it is a doc test now); it encoded from and decoded to
  undefined variables and files.

## 0.2.1 (2026-11-19)
Added
- `Debug` for `Decoder` and `Encoder` (the encoder shows its DTX setting; the state stays
  opaque), so a struct holding a codec can derive `Debug`.

## 0.2.0 (2026-11-18)
One API shape for `amr-nb` and `amr-wb`. Breaking changes, with the migration:
- `Mode::MRDTX` is removed: it is not a bit rate. `Encoder::encode` no longer panics on it,
  and a frame can no longer carry it. Migration: pass a speech mode (DTX is set in
  `Encoder::new`); a SID frame's `mode` is its mode indication, as before.
- `Display` for `Mode` is removed (it printed the same as `Debug`). Migration: `{:?}`.

Added
- `Mode::ALL` (the 8 modes), `Mode::from_index`, `Mode::bits` (serial bits per speech frame).
- `L_FRAME` (160 samples per frame) and `SID_BITS` (35: a SID frame's comfort-noise bits, TS
  26.101 table 3).
- `Hash` for `Mode` and `RxFrameType`.

Fixed
- `rfc4867` writes a SID_FIRST frame's comfort-noise bits as zeros, as TS 26.101 4.2.3
  requires (it sent the encoder's analysis, as opencore-amr does). Decoders don't use them.

## 0.1.1 (2026-11-14)
Changed
- Documentation for users: the README's results summarise the measured conformance, speed
  and robustness, and the code comments no longer refer to development notes.
- `rust-version = "1.88"` (the oldest Rust that builds the library and the example).

## 0.1.0 (2026-11-14)
Added
- First release: AMR-NB (3GPP TS 26.073) encoder and decoder in pure Rust, with
  discontinuous transmission (VAD option 1 or 2) and RFC 4867 packing (`.amr` files, RTP
  payloads octet-aligned and bandwidth-efficient).
- Bit-exact on the whole 3GPP test-vector set, differentially tested against the 3GPP
  reference C, and faster than opencore-amr's C on encoding and decoding.
