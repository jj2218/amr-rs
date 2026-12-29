//! Codec speed: Rust vs the C (-O3: opencore's decoder, vo-amrwbenc) on the 3GPP TS 26.174
//! single-mode vectors (`T_<mode>/T00..T20`), per mode: the decoder on their serial bits, the
//! encoder on their input PCM. `BENCH=dec` or `BENCH=enc` runs one side only. Run via
//! `CRATE=amr-wb just bench` (pins one core). Prints µs/frame (best of BENCH_REPS, default 15)
//! and the speedup. `just profile` runs it once under callgrind.

#[path = "../tests/common/mod.rs"]
mod common;

use amr_wb::{Decoder, Dtx, Encoder, L_FRAME, Mode};
use std::hint::black_box;
use std::time::Instant;

fn reps() -> usize {
    std::env::var("BENCH_REPS")
        .ok()
        .and_then(|r| r.parse().ok())
        .unwrap_or(15)
}

/// `BENCH_MODE=<mode>` (e.g. 1265) runs only that mode (`just bench`, `just profile`).
fn wanted(name: &str) -> bool {
    std::env::var("BENCH_MODE").map_or(true, |m| m == name)
}

/// Exits on an unknown `BENCH_MODE` (it would run nothing) or `BENCH` (it would run both sides).
fn check_mode() {
    if let Ok(m) = std::env::var("BENCH_MODE")
        && !common::MODE_NAMES.contains(&m.as_str())
    {
        eprintln!(
            "bench: unknown BENCH_MODE '{m}' (modes: {})",
            common::MODE_NAMES.join(" ")
        );
        std::process::exit(2);
    }
    if let Ok(b) = std::env::var("BENCH")
        && !["", "dec", "enc"].contains(&b.as_str())
    {
        eprintln!("bench: unknown BENCH '{b}' (dec, enc; unset: both)");
        std::process::exit(2);
    }
}

fn best<F: FnMut()>(mut f: F) -> f64 {
    (0..reps())
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed().as_secs_f64()
        })
        .fold(f64::INFINITY, f64::min)
}

fn main() {
    check_mode();
    let which = std::env::var("BENCH").unwrap_or_default();
    if which != "enc" {
        decoder();
    }
    if which != "dec" {
        encoder();
    }
}

/// Prints one table row.
fn row(name: &str, rust: f64, c: f64, frames: usize) {
    let (ur, uc) = (rust / frames as f64 * 1e6, c / frames as f64 * 1e6);
    println!("{name:<6} {ur:>10.3} {uc:>10.3} {:>7.2}x", uc / ur);
}

/// The "all" row (every mode timed: not with `BENCH_MODE`, nor in a stages build).
fn total(tr: f64, tc: f64, tn: usize) {
    if tn > 0 && std::env::var("BENCH_MODE").is_err() {
        row("all", tr, tc, tn);
        println!("({tn} frames/rep, best of {})", reps());
    }
}

/// `--cfg codec_stages` (`BENCH=stages`): µs per frame per stage (mean of all reps, timer
/// overhead included), then the frame's total.
#[cfg(codec_stages)]
fn stages_row(name: &str, n: usize, frames: usize) {
    let ns = amr_wb::stages::take();
    let per = (frames * reps()) as f64 * 1e3;
    let cols: String = ns[..n]
        .iter()
        .map(|&v| format!(" {:>13.2}", v as f64 / per))
        .collect();
    let total = ns.iter().sum::<u64>() as f64 / per;
    println!("stages {name:<5}{cols}  = {total:.2}");
}

/// The stage table's header.
#[cfg(codec_stages)]
fn stages_head(side: &str, names: &[&str]) {
    let cols: String = names.iter().map(|n| format!(" {n:>13}")).collect();
    println!("stages {side}  {cols}");
}

/// Decoder on the single-mode vectors' serial bits (no DTX), Rust vs opencore, both the same
/// frame loop (homing test, decode, 14-bit output).
fn decoder() {
    let cases = common::cases();
    #[cfg(codec_stages)]
    stages_head("dec", &amr_wb::stages::NAMES_DEC);
    println!("decoder {:>9} {:>10} {:>8}", "rust µs", "c µs", "speedup");
    let (mut tr, mut tc, mut tn) = (0.0, 0.0, 0usize);
    for name in common::MODE_NAMES.iter().filter(|n| wanted(n)) {
        let dir = format!("T_{name}/");
        let mut set: Vec<_> = cases.iter().filter(|c| c.name.starts_with(&dir)).collect();
        set.retain(|c| !c.name.contains("Dtx"));
        let frames: usize = set.iter().map(|c| c.frames.len()).sum();
        #[cfg(codec_stages)]
        amr_wb::stages::take();
        let rust = best(|| {
            for c in &set {
                let mut d = Decoder::new();
                let mut pcm = [0i16; L_FRAME];
                for f in &c.frames {
                    d.decode(f.frame_type, f.mode, &f.bits, &mut pcm);
                    black_box(&pcm);
                }
            }
        });
        #[cfg(codec_stages)]
        {
            stages_row(name, amr_wb::stages::NAMES_DEC.len(), frames);
            continue;
        }
        // the C reads prms without writing them: one copy outside the timing
        let mut prms: Vec<Vec<_>> = set
            .iter()
            .map(|c| c.frames.iter().map(|f| f.prms).collect())
            .collect();
        let c = best(|| {
            for (case, p) in set.iter().zip(prms.iter_mut()) {
                let mut dec = opencore_sys::WbDecoder::new();
                let mut pcm = [0i16; L_FRAME];
                for (f, bits) in case.frames.iter().zip(p.iter_mut()) {
                    dec.decode(f.mode as i16, f.frame_type as i16, bits, &mut pcm);
                    black_box(&pcm);
                }
            }
        });
        row(name, rust, c, frames);
        (tr, tc, tn) = (tr + rust, tc + c, tn + frames);
    }
    total(tr, tc, tn);
}

/// Encoder (DTX off) on the single-mode vectors' input PCM (T00..T20), Rust vs vo-amrwbenc,
/// both through their frame loops (homing test, 14-bit input, serial output).
fn encoder() {
    // the plain T sets only (no DTX, no sync vectors): read only those
    let cases = common::encoder_cases_where(|n| n.starts_with("T_"));
    #[cfg(codec_stages)]
    stages_head("enc", &amr_wb::stages::NAMES_ENC);
    println!("encoder {:>9} {:>10} {:>8}", "rust µs", "c µs", "speedup");
    let (mut tr, mut tc, mut tn) = (0.0, 0.0, 0usize);
    for (m, name) in common::MODE_NAMES
        .iter()
        .enumerate()
        .filter(|(_, n)| wanted(n))
    {
        let dir = format!("T_{name}/");
        let set: Vec<_> = cases
            .iter()
            .filter(|c| c.name.starts_with(&dir) && !c.dtx && !c.sync)
            .collect();
        let frames: usize = set.iter().map(|c| c.input.len() / L_FRAME).sum();
        let mode = Mode::from_index(m).unwrap();
        #[cfg(codec_stages)]
        amr_wb::stages::take();
        let rust = best(|| {
            for c in &set {
                let mut e = Encoder::new(Dtx::Off);
                for f in c.input.as_chunks::<L_FRAME>().0 {
                    black_box(e.encode(mode, f));
                }
            }
        });
        #[cfg(codec_stages)]
        {
            stages_row(name, amr_wb::stages::NAMES_ENC.len(), frames);
            continue;
        }
        let c = best(|| {
            for c in &set {
                let mut e = opencore_sys::WbEncoder::new();
                let mut out = [0i16; 480];
                for f in c.input.as_chunks::<L_FRAME>().0 {
                    black_box(e.encode(m as i32, false, f, &mut out));
                    black_box(&out);
                }
            }
        });
        row(name, rust, c, frames);
        (tr, tc, tn) = (tr + rust, tc + c, tn + frames);
    }
    total(tr, tc, tn);
}
