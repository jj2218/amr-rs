//! `Encoder::encode`, `Decoder::decode_frame` and both `reset`s never allocate, in any mode, DTX
//! setting or receive type, nor does reading a stored stream: a codec holds everything it needs
//! once built. Its own test binary: it replaces the global allocator.
#![allow(unsafe_code)] // a counting global allocator: forwards to `System`

use amr_wb::rfc4867::{read_storage, write_storage};
use amr_wb::{Decoder, Dtx, Encoder, L_FRAME, Mode, RxFrameType};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

#[path = "../src/testutil.rs"]
#[allow(dead_code)] // a part of it
mod testutil;
use testutil::Rng;

/// The system allocator, counting this thread's allocations (`realloc` and `alloc_zeroed`
/// come through `alloc`, the trait's defaults).
struct Counting;

thread_local! {
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: forwards to `System` unchanged; the counter is a const-initialised thread-local
// (no allocation, no destructor).
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.with(|a| a.set(a.get() + 1));
        // SAFETY: the caller's contract, forwarded.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the caller's contract, forwarded.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// The number of allocations `f` makes, and its result.
fn allocs<T>(f: impl FnOnce() -> T) -> (usize, T) {
    let before = ALLOCS.with(Cell::get);
    let r = f();
    (ALLOCS.with(Cell::get) - before, r)
}

#[test]
fn coding_never_allocates() {
    use RxFrameType::*;
    let lost = [
        SpeechProbablyDegraded,
        SpeechLost,
        SpeechBad,
        SidBad,
        NoData,
    ];
    let mut g = Rng::new(1);
    for dtx in [Dtx::Off, Dtx::On] {
        let (mut enc, mut dec) = (Encoder::new(dtx), Decoder::new());
        let mut sent = Vec::new();
        for i in 0..400usize {
            // bursts of noise and near-silence: speech, hangover, SID and NO_DATA frames
            let shift = if i / 40 % 2 == 0 { 2 } else { 14 };
            let pcm: [i16; L_FRAME] = std::array::from_fn(|_| g.u64() as i16 >> shift);
            let mode = Mode::ALL[i % Mode::ALL.len()];
            let (n, mut frame) = allocs(|| enc.encode(mode, &pcm));
            assert_eq!(
                n, 0,
                "{dtx:?}, {mode:?}, frame {i}: encode allocated {n} times"
            );
            sent.push(frame.clone());
            if i % 7 == 6 {
                frame.frame_type = lost[i / 7 % lost.len()];
            }
            let mut out = [0i16; L_FRAME];
            let (n, ()) = allocs(|| dec.decode_frame(&frame, &mut out));
            assert_eq!(
                n, 0,
                "{:?}, frame {i}: decode allocated {n} times",
                frame.frame_type
            );
        }
        let file = write_storage(&sent).unwrap();
        let (n, frames) = allocs(|| read_storage(&file).unwrap().filter(Result::is_ok).count());
        assert_eq!((n, frames), (0, sent.len()), "read_storage");
        let (n, ()) = allocs(|| {
            enc.reset();
            dec.reset();
        });
        assert_eq!(n, 0, "reset allocated {n} times");
    }
}
