//! Proves the playback callback never allocates or frees memory, so it cannot stall on the
//! system allocator. A counting allocator watches only the thread running the callback.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct Counting;
static ALLOCS: AtomicUsize = AtomicUsize::new(0);
thread_local! { static WATCH: Cell<bool> = const { Cell::new(false) }; }

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if WATCH.with(|w| w.get()) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if WATCH.with(|w| w.get()) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static A: Counting = Counting;

mod common;

#[test]
fn playback_callback_does_not_allocate() {
    use tekwave_engine::playback::{graph_queues, PlaybackCore};
    let shared = Arc::new(tekwave_engine::Shared::new());
    let ((mut tx, _old_rx), (old_tx, rx)) = graph_queues();
    let mut c = PlaybackCore::new(shared.clone(), rx, old_tx, 48000, 44100);
    let mut out = vec![0.0f32; 1024 * 2];
    shared.playing.store(true, Ordering::Relaxed);
    shared.loop_start.store(500, Ordering::Relaxed);
    shared.loop_end.store(5000, Ordering::Relaxed);
    shared.loop_on.store(true, Ordering::Relaxed);
    let g1 = Box::new(common::graph(48000));
    let g2 = Box::new(common::graph(48000));
    tx.push(g1).unwrap();
    WATCH.with(|w| w.set(true));
    for i in 0..200 {
        if i == 50 {
            WATCH.with(|w| w.set(false));
            tx.push(g2.clone()).unwrap();
            WATCH.with(|w| w.set(true));
        }
        if i == 120 {
            shared.seek(100);
        }
        c.fill(&mut out, 2);
    }
    WATCH.with(|w| w.set(false));
    assert_eq!(ALLOCS.load(Ordering::Relaxed), 0, "the audio callback allocated or freed memory");
    assert!(out.iter().any(|&v| v != 0.0));
    drop(g2);
}

/// The same callback with every built-in processor on a track and the master: parametric EQ
/// (all band types), 31-band graphic EQ and the true-peak limiter, through graph swaps, a loop,
/// a seek and resampling to the device rate.
#[test]
fn playback_with_every_processor_does_not_allocate() {
    use tekwave_engine::playback::{graph_queues, PlaybackCore};
    let shared = Arc::new(tekwave_engine::Shared::new());
    let ((mut tx, _old_rx), (old_tx, rx)) = graph_queues();
    let mut c = PlaybackCore::new(shared.clone(), rx, old_tx, 48000, 44100);
    let mut out = vec![0.0f32; 1024 * 2];
    shared.playing.store(true, Ordering::Relaxed);
    shared.loop_start.store(500, Ordering::Relaxed);
    shared.loop_end.store(9000, Ordering::Relaxed);
    shared.loop_on.store(true, Ordering::Relaxed);
    let g1 = Box::new(common::graph_with_fx(48000));
    let g2 = Box::new(common::graph_with_fx(48000));
    tx.push(g1).unwrap();
    WATCH.with(|w| w.set(true));
    for i in 0..300 {
        if i == 50 {
            WATCH.with(|w| w.set(false));
            tx.push(g2.clone()).unwrap();
            WATCH.with(|w| w.set(true));
        }
        if i == 120 || i == 200 {
            shared.seek(100 + i as u64);
        }
        c.fill(&mut out, 2);
    }
    WATCH.with(|w| w.set(false));
    assert_eq!(ALLOCS.load(Ordering::Relaxed), 0, "the audio callback allocated or freed memory");
    assert!(out.iter().any(|&v| v != 0.0));
    drop(g2);
}

/// Each processor on its own, block by block, including reset.
#[test]
fn processors_do_not_allocate() {
    use tekwave_core::fx::{BandType, Compressor, EqBand, Gate, GraphicEq, GraphicMode, Limiter, ParamEq};
    use tekwave_dsp::chain::EqProc;
    use tekwave_dsp::dynamics::{CompressorProc, GateProc};
    use tekwave_dsp::limiter::LimiterProc;
    let peq = ParamEq { bands: vec![EqBand { kind: BandType::Highpass, freq: 80.0, order: 7, ..EqBand::default() }, EqBand { kind: BandType::TimeConstant, poles_us: vec![50.0], zeros_us: vec![15.0], ref_hz: 10.0, ..EqBand::default() }], output_gain_db: 0.0 };
    let mut p = EqProc::param(&peq, 44100);
    let mut g = EqProc::graphic(&GraphicEq { mode: GraphicMode::ThirdOctave31, gains_db: vec![2.0; 31], range_db: 12.0, output_gain_db: -1.0 }, 44100);
    let mut l = LimiterProc::new(&Limiter { input_gain_db: 18.0, ..Limiter::default() }, 44100);
    let mut ga = GateProc::new(&Gate { threshold_db: -10.0, ..Gate::default() }, 44100);
    let mut co = CompressorProc::new(&Compressor { lookahead_ms: 5.0, rms_ms: 20.0, sc_hpf_hz: 100.0, ..Compressor::default() }, 44100);
    let mut buf: Vec<f32> = (0..4096).map(|i| (i as f32 * 0.37).sin()).collect();
    WATCH.with(|w| w.set(true));
    for round in 0..50 {
        p.process(&mut buf);
        g.process(&mut buf);
        ga.process(&mut buf);
        co.process(&mut buf);
        l.process(&mut buf);
        if round == 25 {
            ga.reset();
            co.reset();
            co.bypass = true;
            p.reset();
            g.reset();
            l.reset();
            l.bypass = true;
        }
    }
    WATCH.with(|w| w.set(false));
    assert_eq!(ALLOCS.load(Ordering::Relaxed), 0, "a processor allocated or freed memory");
}
