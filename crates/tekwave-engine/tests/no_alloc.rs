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
