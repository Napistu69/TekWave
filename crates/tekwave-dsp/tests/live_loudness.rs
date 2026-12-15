//! Live LUFS against the BS.1770 table and the ebur128 crate (libebur128 port), block by block.
use ebur128::{EbuR128, Mode};
use tekwave_dsp::live_loudness::{k_weighting, LiveLoudness};

#[test]
fn k_weighting_matches_the_bs1770_table_at_48k() {
    let [s, h] = k_weighting(48000.0);
    let want_s = [1.53512485958697, -2.69169618940638, 1.19839281085285, -1.69065929318241, 0.73248077421585];
    let got_s = [s.b0, s.b1, s.b2, s.a1, s.a2];
    for (g, w) in got_s.iter().zip(want_s) {
        assert!((g - w).abs() < 1e-8, "shelf {g} vs {w}");
    }
    assert!((h.a1 + 1.99004745483398).abs() < 1e-8 && (h.a2 - 0.99007225036621).abs() < 1e-8, "{} {}", h.a1, h.a2);
    assert_eq!([h.b0, h.b1, h.b2], [1.0, -2.0, 1.0]);
}

/// Music-like test signal: two tones plus a slow level swing, so the meter has something to follow.
fn signal(rate: u32, secs: f64) -> Vec<f32> {
    let n = (rate as f64 * secs) as usize;
    (0..n)
        .flat_map(|i| {
            let t = i as f64 / rate as f64;
            let env = 0.3 + 0.25 * (std::f64::consts::TAU * 0.7 * t).sin();
            let l = env * (std::f64::consts::TAU * 220.0 * t).sin() + 0.1 * (std::f64::consts::TAU * 3000.0 * t).sin();
            let r = env * (std::f64::consts::TAU * 330.0 * t).sin();
            [l as f32, r as f32]
        })
        .collect()
}

#[test]
fn momentary_and_short_term_match_ebur128_every_100_ms() {
    for rate in [44100u32, 48000, 96000] {
        let x = signal(rate, 8.0);
        let mut live = LiveLoudness::new(rate);
        let mut reference = EbuR128::new(2, rate, Mode::M | Mode::S).unwrap();
        let step = rate as usize / 10;
        let mut worst = 0.0f64;
        for (k, chunk) in x.chunks(step * 2).enumerate() {
            live.process(chunk);
            reference.add_frames_f32(chunk).unwrap();
            if k + 1 >= 4 {
                let (a, b) = (live.momentary().unwrap(), reference.loudness_momentary().unwrap());
                worst = worst.max((a - b).abs());
            } else {
                assert!(live.momentary().is_none());
            }
            if k + 1 >= 30 {
                let (a, b) = (live.short_term().unwrap(), reference.loudness_shortterm().unwrap());
                worst = worst.max((a - b).abs());
            }
        }
        assert!(worst < 0.01, "{rate} Hz: worst difference {worst} LU");
    }
}

#[test]
fn a_997_hz_sine_reads_the_closed_form_level() {
    // Closed form: each channel's mean square is a^2 / 2, the two channels add to a^2, and
    // K-weighting adds its gain at 997 Hz (a fraction of a dB).
    let rate = 48000;
    let a = 10f64.powf(-20.0 / 20.0);
    let x: Vec<f32> = (0..rate as usize * 4).flat_map(|i| { let v = (a * (std::f64::consts::TAU * 997.0 * i as f64 / rate as f64).sin()) as f32; [v, v] }).collect();
    let mut live = LiveLoudness::new(rate);
    live.process(&x);
    let [s, h] = k_weighting(rate as f64);
    let g = s.response_db(rate as f64, 997.0) + h.response_db(rate as f64, 997.0);
    let want = -0.691 + 10.0 * (2.0 * a * a / 2.0).log10() + g;
    let m = live.momentary().unwrap();
    assert!((m - want).abs() < 0.02, "{m} vs {want}");
    assert!((live.short_term().unwrap() - want).abs() < 0.02);
    live.process(&vec![0.0; rate as usize * 2]);
    assert!(live.momentary().is_none(), "silence reads as no level");
    live.reset();
    assert!(live.short_term().is_none());
}
