use std::sync::atomic::Ordering;
use std::sync::Arc;

use tekwave_engine::playback::{graph_queues, PlaybackCore};
use tekwave_engine::record::{new_take_path, ring, InputCore, TakeWriter};
use tekwave_engine::Shared;

mod common;
use common::graph;

fn core(project_rate: u32, device_rate: u32) -> (PlaybackCore, Arc<Shared>, tekwave_engine::playback::GraphTx) {
    let shared = Arc::new(Shared::new());
    let ((tx, _old_rx), (old_tx, rx)) = graph_queues();
    std::mem::forget(_old_rx);
    (PlaybackCore::new(shared.clone(), rx, old_tx, project_rate, device_rate), shared, tx)
}

#[test]
fn stopped_engine_is_silent_and_still() {
    let (mut c, sh, mut tx) = core(48000, 48000);
    tx.push(Box::new(graph(48000))).unwrap();
    let mut out = vec![1.0f32; 512 * 2];
    c.fill(&mut out, 2);
    assert!(out.iter().all(|&v| v == 0.0));
    assert_eq!(sh.position.load(Ordering::Relaxed), 0);
}

#[test]
fn plays_advances_meters_and_stops_at_the_end() {
    let (mut c, sh, mut tx) = core(48000, 48000);
    let g = graph(48000);
    sh.stop_at.store(g.length, Ordering::Relaxed);
    tx.push(Box::new(g)).unwrap();
    sh.playing.store(true, Ordering::Relaxed);
    let mut out = vec![0.0f32; 2048 * 2];
    c.fill(&mut out, 2);
    assert_eq!(sh.position.load(Ordering::Relaxed), 2048);
    assert_eq!(out[999 * 2], 0.0);
    assert!((out[1500 * 2] - 0.25).abs() < 1e-6 && (out[1500 * 2 + 1] - 0.25).abs() < 1e-6);
    let m = sh.take_meters();
    assert!((m.out_peak[0] - 0.25).abs() < 1e-6 && !m.out_clipped);
    assert_eq!(sh.take_meters().out_peak[0], 0.0, "peak hold resets after reading");
    for _ in 0..10 {
        c.fill(&mut out, 2);
    }
    assert!(!sh.playing.load(Ordering::Relaxed), "stopped by itself at the end of the project");
}

#[test]
fn loops_and_seeks() {
    let (mut c, sh, mut tx) = core(48000, 48000);
    tx.push(Box::new(graph(48000))).unwrap();
    sh.loop_start.store(2000, Ordering::Relaxed);
    sh.loop_end.store(3000, Ordering::Relaxed);
    sh.loop_on.store(true, Ordering::Relaxed);
    sh.seek(2500);
    sh.playing.store(true, Ordering::Relaxed);
    let mut out = vec![0.0f32; 1600 * 2];
    c.fill(&mut out, 2);
    // 500 frames to the loop end, back to 2000, then 1100 more.
    assert_eq!(sh.position.load(Ordering::Relaxed), 2100, "500 to the end, wrap, 1000 to the end, wrap, 100");
    c.fill(&mut out, 2);
    let p = sh.position.load(Ordering::Relaxed);
    assert!((2000..=3000).contains(&p), "stays inside the loop ({p})");
    sh.loop_on.store(false, Ordering::Relaxed);
    sh.seek(9000);
    c.fill(out[..200].as_mut(), 2);
    assert_eq!(sh.position.load(Ordering::Relaxed), 9100);
}

#[test]
fn maps_to_mono_and_surround_devices() {
    for ch in [1usize, 4] {
        let (mut c, sh, mut tx) = core(48000, 48000);
        tx.push(Box::new(graph(48000))).unwrap();
        sh.seek(2000);
        sh.playing.store(true, Ordering::Relaxed);
        let mut out = vec![9.0f32; 256 * ch];
        c.fill(&mut out, ch);
        assert!((out[0] - 0.25).abs() < 1e-6);
        if ch == 4 {
            assert!((out[1] - 0.25).abs() < 1e-6 && out[2] == 0.0 && out[3] == 0.0);
        }
    }
}

#[test]
fn converts_when_the_card_runs_at_another_rate() {
    let (mut c, sh, mut tx) = core(48000, 44100);
    tx.push(Box::new(graph(48000))).unwrap();
    sh.playing.store(true, Ordering::Relaxed);
    let mut out = vec![0.0f32; 441 * 2];
    for _ in 0..100 {
        c.fill(&mut out, 2);
    }
    // One second at the card's rate is one second of the project.
    assert_eq!(sh.position.load(Ordering::Relaxed), 48000);
}

#[test]
fn new_graphs_swap_in_and_old_ones_come_back() {
    let shared = Arc::new(Shared::new());
    let ((mut tx, old_rx), (old_tx, rx)) = graph_queues();
    let mut c = PlaybackCore::new(shared.clone(), rx, old_tx, 48000, 48000);
    shared.playing.store(true, Ordering::Relaxed);
    shared.seek(2000);
    let mut out = vec![0.0f32; 64 * 2];
    tx.push(Box::new(graph(48000))).unwrap();
    c.fill(&mut out, 2);
    assert!((out[0] - 0.25).abs() < 1e-6);
    let mut quiet = graph(48000);
    quiet.master_gain = 0.5;
    tx.push(Box::new(quiet)).unwrap();
    c.fill(&mut out, 2);
    assert!((out[0] - 0.125).abs() < 1e-6, "new mix heard on the next buffer");
    assert_eq!(old_rx.slots(), 2, "both replaced graphs handed back to be freed off the audio thread");
}

#[test]
fn recording_pipeline_writes_a_crash_safe_take() {
    let tmp = tempfile::tempdir().unwrap();
    let shared = Arc::new(Shared::new());
    let (tx, rx) = ring(48000, 2);
    let path = new_take_path(tmp.path()).unwrap();
    assert!(path.starts_with(tmp.path().join("recordings")));
    let writer = TakeWriter::start(path.clone(), rx, 48000, 2, 4800).unwrap();
    let mut input = InputCore::new(tx, shared.clone(), 2);
    // Meters work before recording starts, but nothing is written.
    let device = vec![0.5f32; 480 * 3];
    input.push(&device, 3);
    assert_eq!(shared.rec_frames.load(Ordering::Relaxed), 0);
    assert!((shared.take_meters().in_peak[0] - 0.5).abs() < 1e-6);
    shared.recording.store(true, Ordering::Relaxed);
    // 3 seconds from a 3-channel device, in 10 ms buffers; channel 3 is dropped.
    let mut frame_no = 0u32;
    for _ in 0..300 {
        let mut buf = Vec::with_capacity(480 * 3);
        for _ in 0..480 {
            let v = (frame_no % 1000) as f32 / 1000.0;
            buf.extend_from_slice(&[v, -v, 9.0]);
            frame_no += 1;
        }
        input.push(&buf, 3);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    // Before stopping, the header on disk already covers most of the take (flushed every second).
    std::thread::sleep(std::time::Duration::from_millis(300));
    let mid = std::fs::read(&path).unwrap();
    let data_at = mid.windows(4).position(|w| w == b"data").unwrap();
    let in_header = u32::from_le_bytes(mid[data_at + 4..data_at + 8].try_into().unwrap()) as u64 / 8;
    assert!(in_header >= 48000, "header already counts {in_header} frames before stop");
    // Pretend TekWave crashed right now: a copy of the half-written file is repaired from its length.
    let crashed = tmp.path().join("crashed.wav");
    std::fs::write(&crashed, &mid).unwrap();
    let recovered = tekwave_io::wavfix::repair(&crashed).unwrap();
    assert!(recovered >= in_header && recovered >= 96000, "recovered {recovered} frames of 144000 after a crash");
    assert_eq!(tekwave_io::decode_file(&crashed).unwrap().frames() as u64, recovered);
    shared.recording.store(false, Ordering::Relaxed);
    let take = writer.finish().unwrap();
    assert_eq!((take.frames, take.channels, take.rate, take.start_pos), (144000, 2, 48000, 4800));
    assert_eq!(shared.rec_dropped.load(Ordering::Relaxed), 0);
    let a = tekwave_io::decode_file(&path).unwrap();
    assert_eq!(a.frames(), 144000);
    assert!((a.sample(1500, 0) - 0.5).abs() < 1e-6 && (a.sample(1500, 1) + 0.5).abs() < 1e-6);
    let im = tekwave_io::import::commit_take(tmp.path(), &path, "Take 1").unwrap();
    assert!(tmp.path().join(&im.asset.file).is_file());
}

#[test]
fn a_full_ring_drops_whole_buffers_and_counts_them() {
    let shared = Arc::new(Shared::new());
    let (tx, _rx) = rtrb::RingBuffer::<f32>::new(1000);
    let mut input = InputCore::new(tx, shared.clone(), 1);
    shared.recording.store(true, Ordering::Relaxed);
    input.push(&vec![0.1f32; 900], 1);
    input.push(&vec![0.1f32; 900], 1);
    assert_eq!(shared.rec_frames.load(Ordering::Relaxed), 900);
    assert_eq!(shared.rec_dropped.load(Ordering::Relaxed), 900);
}

#[test]
fn device_listing_never_panics_without_a_sound_card() {
    let list = tekwave_engine::list_devices();
    assert!(!list.host.is_empty());
    let mut e = tekwave_engine::Engine::new(48000);
    // Headless CI has no card: this must be a plain error, not a crash. With a card, it opens.
    match e.open_output(None, 48000) {
        Ok(info) => assert!(info.sample_rate > 0),
        Err(msg) => assert!(!msg.is_empty()),
    }
    e.set_graph(graph(48000));
    e.seek(1234);
    assert_eq!(e.position(), 1234);
    e.close_output();
}

/// The live LUFS meter reads exactly what an offline meter reads on the same mix, appears after
/// 400 ms (momentary) and 3 s (short-term), restarts on a seek, and clears when stopped.
#[test]
fn live_lufs_meter_follows_the_mix() {
    use tekwave_dsp::live_loudness::LiveLoudness;
    use tekwave_dsp::mixer::render_range;
    let (mut c, sh, mut tx) = core(48000, 48000);
    tx.push(Box::new(common::sine_graph(48000))).unwrap();
    sh.playing.store(true, Ordering::Relaxed);
    let mut out = vec![0.0f32; 1024 * 2];
    let mut fed = 0u64;
    let mut seen_m = None;
    for _ in 0..(4 * 48000 / 1024) {
        c.fill(&mut out, 2);
        fed += 1024;
        let m = sh.take_meters();
        if fed < 19200 {
            assert!(m.lufs_momentary.is_none(), "no momentary reading before 400 ms");
        }
        if fed < 144000 {
            assert!(m.lufs_short.is_none(), "no short-term reading before 3 s");
        }
        seen_m = m.lufs_momentary.or(seen_m);
    }
    let m = sh.take_meters();
    let mut offline = LiveLoudness::new(48000);
    let (mix, _) = render_range(&mut common::sine_graph(48000), 0, fed);
    offline.process(&mix.samples);
    let (want_m, want_s) = (offline.momentary().unwrap() as f32, offline.short_term().unwrap() as f32);
    assert!((m.lufs_momentary.unwrap() - want_m).abs() < 1e-3, "{:?} vs {want_m}", m.lufs_momentary);
    assert!((m.lufs_short.unwrap() - want_s).abs() < 1e-3, "{:?} vs {want_s}", m.lufs_short);
    // Closed form: the mono clip plays at 0.1 in both channels, so mean square 0.005 + 0.005,
    // -0.691 + 10 log10(0.01) = -20.69 LUFS, plus K-weighting's +0.69 dB at 997 Hz = -20.0.
    assert!(seen_m.is_some() && (want_m + 20.0).abs() < 0.05, "{want_m}");
    sh.seek(0);
    c.fill(&mut out, 2);
    assert!(sh.take_meters().lufs_momentary.is_none(), "a seek starts the meter afresh");
    sh.playing.store(false, Ordering::Relaxed);
    c.fill(&mut out, 2);
    let m = sh.take_meters();
    assert!(m.lufs_momentary.is_none() && m.lufs_short.is_none(), "stopped: no reading");
}

/// While playing, the engine reports gain reduction for a track whose limiter is driven 12 dB
/// into its ceiling (graph_with_fx) and for the master; the readings clear after each read.
#[test]
fn gain_reduction_meters_while_playing() {
    let (mut c, sh, mut tx) = core(48000, 48000);
    tx.push(Box::new(common::graph_with_fx(48000))).unwrap();
    sh.playing.store(true, Ordering::Relaxed);
    let mut out = vec![0.0f32; 1024 * 2];
    for _ in 0..8 {
        c.fill(&mut out, 2);
    }
    let m = sh.take_meters();
    assert!(m.gr_tracks[0] > 6.0, "track 1's limiter is working hard: {}", m.gr_tracks[0]);
    assert!(m.gr_master > 0.5, "master dynamics working: {}", m.gr_master);
    assert!(m.gr_tracks[2..].iter().all(|&v| v == 0.0), "no such tracks");
    let again = sh.take_meters();
    assert_eq!(again.gr_master, 0.0, "readings clear when read");
}
