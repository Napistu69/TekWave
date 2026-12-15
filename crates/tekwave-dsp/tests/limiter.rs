//! True-peak limiter: torture signals measured with ebur128's true-peak meter and with our own
//! 32x reference, gain-reduction release, latency, bypass, and offline = real-time.
use ebur128::{EbuR128, Mode};
use tekwave_core::fx::Limiter;
use tekwave_dsp::limiter::LimiterProc;

fn db(x: f64) -> f64 {
    20.0 * x.log10()
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
    }
}

/// Interleaved stereo test signals, 1.5 s long.
fn signals(rate: u32) -> Vec<(&'static str, Vec<f32>)> {
    let r = rate as f64;
    let n = (r * 1.5) as usize;
    let st = |f: &dyn Fn(usize) -> (f64, f64)| -> Vec<f32> { (0..n).flat_map(|i| { let (a, b) = f(i); [a as f32, b as f32] }).collect() };
    let tau = 2.0 * std::f64::consts::PI;
    let mut rng = Rng(0x1234_5678_9abc_def1);
    let noise: Vec<f32> = (0..2 * n).map(|_| rng.next() as f32).collect();
    vec![
        ("fs/4 sine at 45 degrees (peaks between samples)", st(&|i| { let v = (tau * 0.25 * i as f64 + 0.25 * std::f64::consts::PI).sin(); (v, v) })),
        ("sine sweep 20 Hz-20 kHz", st(&|i| { let t = i as f64 / r; let k = (20000f64 / 20.0).ln() / 1.5; let v = 0.9 * (tau * 20.0 * ((k * t).exp() - 1.0) / k).sin(); (v, -v) })),
        ("full-scale white noise", noise),
        ("1 kHz square (hard edges)", st(&|i| { let v = if (i as f64 * 1000.0 / r).fract() < 0.5 { 0.95 } else { -0.95 }; (v, v) })),
        ("8 kHz sine", st(&|i| { let v = (tau * 8000.0 * i as f64 / r).sin(); (v, 0.5 * v) })),
        ("alternating clicks", st(&|i| { let v = if i % 257 == 0 { 1.0 } else if i % 257 == 1 { -1.0 } else { 0.0 }; (v, -v) })),
        ("near-Nyquist sine 0.45 fs", st(&|i| { let v = (tau * 0.45 * i as f64 + 1.0).sin(); (v, v) })),
    ]
}

fn run(l: &Limiter, rate: u32, x: &[f32], block: usize) -> (Vec<f32>, usize) {
    let mut p = LimiterProc::new(l, rate);
    let mut y = x.to_vec();
    for c in y.chunks_mut(block * 2) {
        p.process(c);
    }
    (y, p.latency())
}

fn ebur_tp(x: &[f32], rate: u32) -> f64 {
    let mut m = EbuR128::new(2, rate, Mode::TRUE_PEAK).unwrap();
    m.add_frames_f32(x).unwrap();
    db((0..2).map(|c| m.true_peak(c).unwrap()).fold(0.0, f64::max))
}

/// Reference true peak of frames from..to: 32x oversampling with a long (2 x 64 taps)
/// Kaiser-windowed sinc, reading real neighbours on both sides (no cut edges).
fn ref_tp(x: &[f32], from: usize, to: usize) -> f64 {
    let (half, os, beta) = (64i64, 32usize, 10.0);
    let i0 = |v: f64| { let (mut s, mut t, mut k) = (1.0, 1.0, 1.0); while t > 1e-14 * s { t *= (v / (2.0 * k)).powi(2); s += t; k += 1.0; } s };
    let taps: Vec<Vec<f64>> = (0..os).map(|p| (-half + 1..=half).map(|k| {
        let t = k as f64 - p as f64 / os as f64;
        let sinc = if t == 0.0 { 1.0 } else { (std::f64::consts::PI * t).sin() / (std::f64::consts::PI * t) };
        let u = t / half as f64;
        sinc * if u.abs() < 1.0 { i0(beta * (1.0 - u * u).sqrt()) / i0(beta) } else { 0.0 }
    }).collect()).collect();
    let n = x.len() / 2;
    let mut peak = 0f64;
    for c in 0..2 {
        let s = |i: i64| if i < 0 || i >= n as i64 { 0.0 } else { x[2 * i as usize + c] as f64 };
        for m in from as i64..to.min(n) as i64 {
            for tp in &taps {
                let v: f64 = tp.iter().enumerate().map(|(j, h)| h * s(m + half - j as i64)).sum();
                peak = peak.max(v.abs());
            }
        }
    }
    db(peak)
}

/// Measured worst overshoot of the true-peak ceiling (7 torture signals x 3 rates x 4 settings),
/// characterised on Dec 14, 2026 (see CHANGELOG):
/// * band-limited signals (sines, sweep, square, clicks): 32x reference at most +0.071 dB;
///   ebur128's 4x meter reads at most +0.109 dB (its own estimate error on a 20 kHz sweep:
///   the reference shows 0.000 dB there).
/// * full-scale white noise flat to Nyquist (a worst case music does not reach): +0.399 dB
///   (32x reference), +0.320 dB (ebur128).
const TOL_BANDLIMITED_REF: f64 = 0.1;
const TOL_BANDLIMITED_EBUR: f64 = 0.15;
const TOL_NOISE: f64 = 0.5;

#[test]
fn true_peak_stays_within_the_measured_tolerance() {
    let mut worst = [-99.0f64; 4];
    for rate in [44100, 48000, 96000] {
        for (name, x) in signals(rate) {
            let noise = name.contains("noise");
            for (gain, ceiling) in [(6.0, -1.0), (12.0, -1.0), (24.0, -0.1), (12.0, -6.0)] {
                let l = Limiter { input_gain_db: gain, ceiling_dbtp: ceiling, ..Limiter::default() };
                let (y, _) = run(&l, rate, &x, 512);
                let e = ebur_tp(&y, rate) - ceiling;
                let (lim_e, i) = if noise { (TOL_NOISE, 2) } else { (TOL_BANDLIMITED_EBUR, 0) };
                assert!(e <= lim_e, "{rate} Hz {name}, +{gain} dB, ceiling {ceiling}: ebur128 over by {e:.3} dB");
                worst[i] = worst[i].max(e);
                // The 32x reference is slow: check the default ceiling at +12 dB with it.
                if ceiling == -1.0 && gain == 12.0 {
                    let r = ref_tp(&y, 0, 30000) - ceiling;
                    let lim_r = if noise { TOL_NOISE } else { TOL_BANDLIMITED_REF };
                    assert!(r <= lim_r, "{rate} Hz {name}: 32x reference over by {r:.3} dB");
                    worst[i + 1] = worst[i + 1].max(r);
                }
            }
        }
    }
    println!("worst overshoot: band-limited ebur128 {:+.3} / 32x {:+.3} dB; white noise ebur128 {:+.3} / 32x {:+.3} dB", worst[0], worst[1], worst[2], worst[3]);
}

#[test]
fn quiet_audio_passes_untouched_after_the_delay() {
    let rate = 48000;
    let x: Vec<f32> = (0..20000).flat_map(|i| { let v = 0.5 * (i as f32 * 0.03).sin(); [v, -0.3 * v] }).collect();
    let (y, lat) = run(&Limiter::default(), rate, &x, 256);
    assert_eq!(lat, 240 + 31, "5 ms look-ahead at 48 kHz plus the detector");
    assert!(y[..2 * lat].iter().all(|v| *v == 0.0));
    assert_eq!(&y[2 * lat..], &x[..x.len() - 2 * lat], "bit-exact when nothing needs limiting");
}

#[test]
fn bypass_is_the_delayed_input_and_keeps_timing() {
    let rate = 44100;
    let x: Vec<f32> = (0..10000).flat_map(|i| { let v = 1.5 * (i as f32 * 0.1).sin(); [v, v] }).collect();
    let mut p = LimiterProc::new(&Limiter { input_gain_db: 6.0, ..Limiter::default() }, rate);
    p.bypass = true;
    let lat = p.latency();
    let mut y = x.clone();
    p.process(&mut y);
    assert_eq!(&y[2 * lat..], &x[..x.len() - 2 * lat]);
}

#[test]
fn block_size_does_not_change_the_result_and_reset_starts_fresh() {
    let rate = 48000;
    let x = signals(rate).remove(2).1;
    let l = Limiter { input_gain_db: 12.0, ..Limiter::default() };
    let (whole, _) = run(&l, rate, &x, x.len());
    for block in [1, 7, 64, 512, 4096] {
        assert_eq!(run(&l, rate, &x, block).0, whole, "block {block}");
    }
    let mut p = LimiterProc::new(&l, rate);
    let mut a = x.clone();
    p.process(&mut a);
    p.reset();
    let mut b = x.clone();
    p.process(&mut b);
    assert_eq!(a, b, "reset clears all state");
}

#[test]
fn gain_comes_down_before_the_peak_and_recovers_with_the_release_time() {
    let rate = 48000;
    let n = rate as usize * 2;
    let burst = rate as usize / 2; // 0.5 s loud, then quiet
    let x: Vec<f32> = (0..n).flat_map(|i| { let a = if i >= rate as usize / 4 && i < rate as usize / 4 + burst { 4.0 } else { 0.1 }; let v = a * (i as f32 * 0.05).sin(); [v, v] }).collect();
    for release_ms in [20.0, 80.0, 500.0] {
        let l = Limiter { release_ms, ..Limiter::default() };
        let (y, lat) = run(&l, rate, &x, 512);
        let c = 10f32.powf(-1.0 / 20.0);
        assert!(y.iter().all(|v| v.abs() <= c * 1.0001), "no sample over the ceiling at the attack");
        // After the burst ends the gain climbs back to 1; measure the time to get within 1 dB.
        let end = rate as usize / 4 + burst + lat;
        let gain_at = |i: usize| (y[2 * i] / x[2 * (i - lat)]).abs();
        let back = (end..n).find(|i| { let s = x[2 * (i - lat)]; s.abs() > 0.05 && gain_at(*i) > 10f32.powf(-1.0 / 20.0) }).unwrap() - end;
        let ms = back as f64 * 1000.0 / rate as f64;
        // One-pole release from about -13 dB (gain 0.22) to -1 dB (0.89): 1 - 0.78 e^(-t/T) = 0.89
        // gives t = 1.96 T, plus up to one 5 ms look-ahead window of averaging.
        println!("release {release_ms} ms: back within 1 dB after {ms:.1} ms (expected about {:.1})", 1.96 * release_ms);
        assert!(ms >= 1.7 * release_ms && ms <= 2.2 * release_ms + 6.0, "release {release_ms} ms took {ms:.1} ms");
    }
}
