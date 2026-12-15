//! Gate/expander and compressor against their formulas and timing.
use tekwave_core::fx::{Compressor, Gate};
use tekwave_dsp::dynamics::{CompressorProc, GateProc, GateState};

const RATE: u32 = 48000;

fn db(x: f64) -> f64 {
    20.0 * x.log10()
}
fn constant(level_db: f64, frames: usize) -> Vec<f32> {
    vec![10f64.powf(level_db / 20.0) as f32; frames * 2]
}
/// The textbook soft-knee curve (Giannoulis et al. 2012, eq. 4), written out independently.
fn curve(x: f64, t: f64, r: f64, w: f64) -> f64 {
    let s = if r.is_infinite() { 0.0 } else { 1.0 / r };
    if 2.0 * (x - t) < -w {
        x
    } else if 2.0 * (x - t).abs() <= w && w > 0.0 {
        x + (s - 1.0) * (x - t + w / 2.0).powi(2) / (2.0 * w)
    } else {
        t + (x - t) * s
    }
}

#[test]
fn compressor_static_curve_matches_the_formula() {
    for (ratio, r) in [(2.0, 2.0), (4.0, 4.0), (10.0, 10.0), (100.0, f64::INFINITY)] {
        for knee in [0.0, 6.0, 12.0] {
            let c = Compressor { threshold_db: -30.0, ratio, knee_db: knee, attack_ms: 1.0, release_ms: 5.0, ..Compressor::default() };
            for step in 0..=20 {
                let x = -60.0 + 3.0 * step as f64; // threshold +/- 30 dB
                let mut p = CompressorProc::new(&c, RATE);
                let mut s = constant(x, RATE as usize / 2);
                p.process(&mut s);
                let got = db(s[s.len() - 1] as f64);
                let want = curve(x, -30.0, r, knee);
                assert!((got - want).abs() < 0.05, "ratio {ratio} knee {knee} in {x}: {got:.3} vs {want:.3}");
            }
        }
    }
}

/// Frames until a quantity moving from a to b passes 63.2 percent of the way.
fn t63(v: &[f64], a: f64, b: f64) -> f64 {
    let goal = a + (b - a) * (1.0 - (-1.0f64).exp());
    v.iter().position(|x| if b > a { *x >= goal } else { *x <= goal }).unwrap() as f64
}

#[test]
fn compressor_attack_and_release_times_are_within_5_percent() {
    for (attack, release) in [(1.0, 50.0), (10.0, 150.0), (50.0, 1000.0)] {
        // Hard knee, infinite ratio: reduction = level - threshold, so it is easy to read.
        let c = Compressor { threshold_db: -40.0, ratio: 100.0, knee_db: 0.0, attack_ms: attack, release_ms: release, ..Compressor::default() };
        let mut p = CompressorProc::new(&c, RATE);
        let n = (RATE as f64 * (release / 1000.0) * 8.0) as usize + RATE as usize;
        let mut quiet = constant(-60.0, 1000);
        p.process(&mut quiet);
        let mut red = Vec::new();
        for _ in 0..n {
            let mut f = constant(-10.0, 1);
            p.process(&mut f);
            red.push(p.reduction_db());
        }
        let ta = t63(&red, 0.0, 30.0) / RATE as f64 * 1000.0;
        red.clear();
        for _ in 0..n {
            let mut f = constant(-60.0, 1);
            p.process(&mut f);
            red.push(p.reduction_db());
        }
        let tr = t63(&red, 30.0, 0.0) / RATE as f64 * 1000.0;
        println!("attack {attack} ms -> {ta:.2} ms, release {release} ms -> {tr:.2} ms");
        assert!((ta / attack - 1.0).abs() < 0.05, "attack {attack}: {ta}");
        assert!((tr / release - 1.0).abs() < 0.05, "release {release}: {tr}");
    }
}

#[test]
fn compressor_is_bit_exact_at_ratio_one_and_mix_zero() {
    let x: Vec<f32> = (0..20000).map(|i| ((i as f32) * 0.01).sin() * 0.9).collect();
    let mut p = CompressorProc::new(&Compressor { ratio: 1.0, makeup_db: 0.0, ..Compressor::default() }, RATE);
    let mut y = x.clone();
    p.process(&mut y);
    assert_eq!(x, y);
    let c = Compressor { mix: 0.0, lookahead_ms: 2.0, ..Compressor::default() };
    let mut p = CompressorProc::new(&c, RATE);
    let lat = p.latency();
    assert_eq!(lat, 96);
    let mut y = x.clone();
    p.process(&mut y);
    assert_eq!(&y[2 * lat..], &x[..x.len() - 2 * lat], "fully dry and delayed by the look-ahead");
}

#[test]
fn compressor_auto_makeup_and_denormals() {
    let c = Compressor { threshold_db: -20.0, ratio: 4.0, knee_db: 0.0, auto_makeup: true, ..Compressor::default() };
    assert!((c.makeup() - 7.5).abs() < 1e-12, "half of the 15 dB reduction at 0 dBFS");
    let mut p = CompressorProc::new(&c, RATE);
    let mut tiny = vec![1e-30f32; 20000];
    p.process(&mut tiny);
    assert!(tiny.iter().all(|v| v.is_finite()));
    assert_eq!(p.reduction_db(), 0.0);
}

#[test]
fn gate_opens_exactly_look_ahead_before_the_burst() {
    for look in [0.0, 3.0, 10.0] {
        let g = Gate { threshold_db: -30.0, close_db: -36.0, range_db: -60.0, attack_ms: 0.5, hold_ms: 10.0, release_ms: 20.0, lookahead_ms: look, ratio: 0.0 };
        let mut p = GateProc::new(&g, RATE);
        let lat = p.latency();
        // Quiet noise floor (-50 dBFS), then a -6 dBFS burst at frame 20000.
        let n = 30000;
        let start = 20000;
        let x: Vec<f32> = (0..n).flat_map(|i| { let v = if i >= start { 0.5 * ((i as f32) * 0.05).sin().signum() } else { 0.00316 * ((i as f32) * 0.3).sin().signum() }; [v, v] }).collect();
        let mut y = x.clone();
        p.process(&mut y);
        let gain = |i: usize| (y[2 * i] / x[2 * (i - lat)]).abs() as f64;
        let floor = 10f64.powf(-60.0 / 20.0);
        // Output frame k carries input frame k - lat; the gate starts opening when the detector
        // sees the burst at input frame start, which is output frame start.
        assert!((gain(start - 1) - floor).abs() < 1e-9, "still closed just before ({look} ms)");
        assert!(gain(start) > floor * 1.01, "opening at the expected frame ({look} ms)");
        assert!(gain(start + lat) > 0.5 || lat < 48, "mostly open when the burst arrives");
        assert!((db(gain(start - 2000)) + 60.0).abs() < 0.1, "depth within 0.1 dB of range");
    }
}

#[test]
fn gate_does_not_chatter_on_a_decaying_tail() {
    let g = Gate { threshold_db: -30.0, close_db: -40.0, hold_ms: 5.0, lookahead_ms: 0.0, ..Gate::default() };
    let mut p = GateProc::new(&g, RATE);
    let n = RATE as usize * 2;
    let mut closes = 0;
    let mut last = GateState::Open;
    let mut rng = 12345u64;
    for i in 0..n {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let noise = ((rng >> 33) as f64 / (1u64 << 31) as f64 - 0.5) * 0.004;
        // 0 dBFS decaying by 40 dB per second, plus a little noise around the thresholds.
        let env = 10f64.powf(-40.0 * i as f64 / RATE as f64 / 20.0);
        let v = (env * if i % 2 == 0 { 1.0 } else { -1.0 } + noise) as f32;
        let mut f = [v, v];
        p.process(&mut f);
        if last != GateState::Closed && p.state == GateState::Closed {
            closes += 1;
        }
        last = p.state;
    }
    assert_eq!(closes, 1, "the gate closes once, with no chatter");
}

#[test]
fn gate_is_transparent_when_open_and_expander_follows_its_ratio() {
    let x: Vec<f32> = (0..20000).flat_map(|i| { let v = 0.5 * ((i as f32) * 0.02).sin().signum(); [v, -v] }).collect();
    let mut p = GateProc::new(&Gate { threshold_db: -80.0, close_db: -80.0, ..Gate::default() }, RATE);
    let lat = p.latency();
    let mut y = x.clone();
    p.process(&mut y);
    assert_eq!(&y[2 * lat..], &x[..x.len() - 2 * lat], "always open: bit-exact after the delay");
    for ratio in [2.0, 4.0] {
        let g = Gate { threshold_db: -30.0, close_db: -30.0, ratio, range_db: -80.0, lookahead_ms: 0.0, hold_ms: 0.0, ..Gate::default() };
        let mut p = GateProc::new(&g, RATE);
        let mut s = constant(-40.0, RATE as usize);
        p.process(&mut s);
        let got = db(s[s.len() - 1] as f64) + 40.0;
        let want = -10.0 * (ratio - 1.0);
        assert!((got - want).abs() < 0.05, "expander {ratio}:1 gives {got:.3} dB, want {want}");
    }
}
