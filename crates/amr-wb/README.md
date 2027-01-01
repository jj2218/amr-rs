# amr-wb

AMR-WB (Adaptive Multi-Rate Wideband, ITU-T G.722.2) speech codec in pure Rust: encoder and
decoder for `.awb` files, RTP streams (VoIP, VoLTE) and the audio samples of 3GP or MP4 files, at
16 kHz. Bit-exact with 3GPP TS 26.173, faster than the C codecs on x86-64, no dependencies,
`no_std` with `alloc`.

Use it instead of binding opencore-amr (`libopencore-amrwb`, the decoder) and vo-amrwbenc (the
encoder), from which it is ported, each corrected to the specification where it differs. AMR-WB+
is another codec, not supported.

| Your data | Crate |
|---|---|
| 16 kHz AMR-WB (amrwb): `.awb` starting `#!AMR-WB\n`, RTP `AMR-WB/16000`, MP4 `sawb` | `amr-wb` |
| 8 kHz AMR (amrnb): `.amr` starting `#!AMR\n`, RTP `AMR/8000`, MP4 `samr` | [`amr-nb`](https://crates.io/crates/amr-nb) |

```rust
use amr_wb::{Decoder, Dtx, Encoder, L_FRAME, Mode, rfc4867};

fn main() -> Result<(), rfc4867::Error> {
    let samples = vec![0i16; 50 * L_FRAME]; // one second of 16 kHz, 16-bit PCM

    let mut enc = Encoder::new(Dtx::On); // comfort noise in pauses
    let frames: Vec<_> = samples.as_chunks::<L_FRAME>().0.iter()
        .map(|pcm| enc.encode(Mode::MD1265, pcm))
        .collect();
    let awb = rfc4867::write_storage(&frames)?; // the `.awb` file's bytes

    let mut dec = Decoder::new();
    let mut pcm = [0i16; L_FRAME]; // 20 ms at 16 kHz
    for frame in rfc4867::read_storage(&awb)? {
        // A damaged frame is concealed like a lost one (`?` would lose the audio before it) and
        // reported: reading goes on at the next frames that fit.
        let frame = frame.unwrap_or_else(|e| {
            eprintln!("{e}");
            rfc4867::Frame::no_data()
        });
        dec.decode_frame(&frame, &mut pcm);
    }
    Ok(())
}
```

Input at another rate must be resampled first and mixed to mono, for example with
[`sample-rate`](https://crates.io/crates/sample-rate)'s `convert`; `as_chunks` drops a last partial
frame (pad it with zeros to keep it). RTP payloads, octet-aligned and bandwidth-efficient:
`rfc4867::read_rtp` and `write_rtp`. A packet that didn't arrive: decode `Frame::no_data()` for each
of its frames.

Frames without a file around them (a 3GP or MP4 sample, a protocol of your own):
`rfc4867::read_frames` and `write_frames`; `frame_len` gives a frame's size from its first octet.

A command-line example converts raw 16 kHz PCM to `.awb` and back:
`cargo run --release --example awb -- encode speech.raw speech.awb 12.65`.

## Results
Measured, with the recipe that reproduces each number, in
[`docs/RESULTS.md`](https://github.com/jj2218/amr-rs/blob/main/docs/RESULTS.md#amr-wb-amr-wb-decoder)
(decoder) and [its encoder section](https://github.com/jj2218/amr-rs/blob/main/docs/RESULTS.md#amr-wb-encoder-amr-wb-ts-26190).

- **Bit-exact on the whole 3GPP TS 26.174 decoder set** (v19.0.0): 221/221 cases, 119,660
  frames, every mode, mode switching and DTX. opencore-amr gets 189/221.
- **Encoder bit-exact on the whole TS 26.174 encoder set**: 3,101/3,101 cases (every mode,
  DTX, mode switching, frame and bit synchronisation), with the two encoder changes since
  vo-amrwbenc (CR 26.173-0032 and -0036). vo-amrwbenc gets 3,006/3,101.
- **Encoder ≈1.6× the speed of vo-amrwbenc** on x86-64 (1.51–1.63× per mode) with runtime AVX2
  dispatch; the portable code 1.05× (0.95–1.24× per mode).
- **Differentially tested against the TS 26.173 reference C**: the whole decoder on 1,600
  stress streams (corrupted and random bits, bad, lost and degraded frames, SID and NO_DATA
  sequences, mode switching), the whole encoder on 64 stress streams (speech up to clipping,
  noise, tones, silence, homing, DTX, mode switching), and the filters and operators of both
  one by one, bit-exact.
- **`.awb` files**: every vector, packed per RFC 4867 and read back, decodes bit-exactly;
  the reader agrees with the TS 26.173 reference's on 20,000 random frames, and the writer's
  output for the encoder's frames (DTX, every mode) is byte-equal to the reference's.
- **≈2.5× the speed of opencore-amr's C decoder** on x86-64 (-O3; 2.28–2.65× per mode) with
  runtime AVX2 dispatch; the portable code 1.80×.
- **Fuzzed against the TS 26.173 reference**: the decoder on arbitrary frames (1 h), the
  encoder on arbitrary PCM (30 min, comfort noise included).
- **Ten defects of opencore's decoder fixed** (saturation, rounding, shift counts, the
  synthesis filters' scaling for comfort noise, concealment gains, comfort-noise muting): see
  the results page. One more, an out-of-bounds table read shared with the reference C, would
  be a panic in Rust and is handled exactly.

**One deliberate difference from TS 26.173:** NO_DATA frames are handled as before
CR 26.173-0027..29 (2007), as opencore does. A NO_DATA frame during speech starts the
comfort-noise hangover at once; the current specification first waits for 8 frames without
voice activity. Both agree on every conformance vector and differ only in the comfort noise
after NO_DATA frames that arrive mid-speech.

## Scope
The only `unsafe` is `src/simd.rs` (runtime AVX2 dispatch, AVX2 kernels). Single channel. RTP
without interleaving, CRCs or robust sorting (the SDP defaults); `.awb` files without the
multi-channel header. Frame types 10–13 (reserved) are reported as errors. Integer arithmetic only:
the same output on every target (tested: x86-64, aarch64); builds for `wasm32-unknown-unknown`.
Needs Rust 1.88 or later.

`no_std` (with `alloc`) without the default feature `std`: `default-features = false`, the output
the same. `std` only adds the run-time AVX2 detection on x86-64; without it, AVX2 is used where
the build enables it (`-C target-feature=+avx2`).

## Patents
As far as our search went (December 2026: the patent pool's list and the declarations at ETSI and
ITU, status from Google Patents), the patents declared for the AMR-WB codec itself have expired in
the US and in Europe, the last in May 2024 (US 7280959), with one exception: Nokia's "AMR-WB DTX
synchronization" (US 8090588, to November 2030; EP 2201565, to August 2028), declared for a change
that TS 26.173 made in 2007 to the handling of NO_DATA frames. This crate does not implement that
change: it is the deliberate difference described above.

Two VoiceAge patents still in force in the US turn up in searches for AMR-WB, but are declared at
ETSI for other codecs: US 7933769 (to October 2027, low-frequency emphasis of transform
coefficients) for AMR-WB+, and US 8255207 (to July 2029, realigning glottal pulses after lost
frames) for EVS. This crate has no transform coding, and its concealment does not locate or realign
pulses.

The encoder includes a 2016 correction by Qualcomm and VoiceAge (CR 26.173-0032), for which we
found no declared patent. Some declarations give no patent numbers and could not be checked, nor
were other countries. This crate's Apache-2.0 licence, like opencore-amr's, grants no rights under
any third party's patents. This is not legal advice.

## License
Apache-2.0 ([LICENSE](https://github.com/jj2218/amr-rs/blob/main/crates/amr-wb/LICENSE)).
The decoder is derived from opencore-amr 0.1.6, the encoder from vo-amrwbenc 0.1.3 (both
Apache-2.0) and, through them, from the 3GPP TS 26.173 code; see
[NOTICE](https://github.com/jj2218/amr-rs/blob/main/crates/amr-wb/NOTICE).
