//! Encode raw PCM to an `.awb` file, or decode one back.
//!
//! ```text
//! cargo run --release --example awb -- encode speech.raw speech.awb [mode] [dtx]
//! cargo run --release --example awb -- decode speech.awb speech.raw
//! ```
//!
//! Raw PCM is 16 kHz, 16-bit little-endian mono, e.g. from
//! `ffmpeg -i in.wav -f s16le -ar 16000 -ac 1 speech.raw`. `mode` is the bit rate in kbit/s
//! (6.60, 8.85, 12.65, 14.25, 15.85, 18.25, 19.85, 23.05, 23.85; default 12.65); `dtx` turns
//! on discontinuous transmission. A final partial frame is padded with silence. Decoding
//! conceals unreadable frames like lost ones.

use amr_wb::{Decoder, Dtx, Encoder, L_FRAME, Mode, rfc4867};
use std::error::Error;
use std::process::ExitCode;

/// The mode of a bit rate in kbit/s ("12.2").
fn mode(rate: &str) -> Option<Mode> {
    let kbps: f64 = rate.parse().ok()?;
    let rate = (kbps * 1000.0).round() as u32;
    Mode::ALL.into_iter().find(|m| m.bit_rate() == rate)
}

fn encode(input: &str, output: &str, mode: Mode, dtx: Dtx) -> Result<usize, Box<dyn Error>> {
    let bytes = std::fs::read(input)?;
    let samples: Vec<i16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&b| i16::from_le_bytes(b))
        .collect();
    let mut enc = Encoder::new(dtx);
    let frames: Vec<rfc4867::Frame> = samples
        .chunks(L_FRAME)
        .map(|chunk| {
            let mut pcm = [0i16; L_FRAME];
            pcm[..chunk.len()].copy_from_slice(chunk);
            enc.encode(mode, &pcm)
        })
        .collect();
    std::fs::write(output, rfc4867::write_storage(&frames)?)?;
    Ok(frames.len())
}

fn decode(input: &str, output: &str) -> Result<usize, Box<dyn Error>> {
    let file = std::fs::read(input)?;
    let mut dec = Decoder::new();
    let mut out = Vec::new();
    let mut n = 0;
    for frame in rfc4867::read_storage(&file)? {
        // Conceal an unreadable frame like a lost one; reading goes on at the next that fit.
        let frame = frame.unwrap_or_else(|e| {
            eprintln!("{input}: frame {n}: {e} (concealed)");
            rfc4867::Frame::no_data()
        });
        let mut pcm = [0i16; L_FRAME];
        dec.decode_frame(&frame, &mut pcm);
        out.extend(pcm.iter().flat_map(|s| s.to_le_bytes()));
        n += 1;
    }
    std::fs::write(output, out)?;
    Ok(n)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args.iter().map(String::as_str).collect::<Vec<_>>()) {
        Ok(frames) => eprintln!("{frames} frames ({:.2} s)", frames as f64 * 0.02),
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

/// The command line without the program name; the number of frames written. Public for the
/// conformance test, which runs every encoder vector through it (`tests/enc_conformance.rs`).
///
/// # Errors
///
/// A usage error, an unreadable or unwritable file, or a malformed stream.
pub fn run(args: &[&str]) -> Result<usize, Box<dyn Error>> {
    let usage = "usage: awb encode <in.raw> <out.awb> [mode] [dtx] | awb decode <in.awb> <out.raw>";
    Ok(match *args {
        ["encode", input, output, ref rest @ ..] => {
            let (mut rate, mut dtx) = (Mode::MD1265, Dtx::Off);
            for &opt in rest {
                match (opt, mode(opt)) {
                    ("dtx", _) => dtx = Dtx::On,
                    (_, Some(m)) => rate = m,
                    _ => return Err(format!("unknown option {opt}: {usage}").into()),
                }
            }
            encode(input, output, rate, dtx)?
        }
        ["decode", input, output] => decode(input, output)?,
        _ => return Err(usage.into()),
    })
}
