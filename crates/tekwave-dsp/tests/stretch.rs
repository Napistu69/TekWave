//! Tempo and pitch change: lengths, pitch and level against what they should be.
use tekwave_core::audio::{sine, AudioBuffer};
use tekwave_dsp::stretch::change;

const R: u32 = 48000;

/// Frequency from upward zero crossings over the middle half (skips the edges).
fn freq(a: &AudioBuffer, ch: usize) -> f64 {
    let x = a.channel(Some(ch));
    let (s, e) = (x.len() / 4, 3 * x.len() / 4);
    let ups: Vec<usize> = (s + 1..e).filter(|&i| x[i - 1] < 0.0 && x[i] >= 0.0).collect();
    (ups.len() - 1) as f64 * R as f64 / (ups[ups.len() - 1] - ups[0]) as f64
}
fn rms(a: &AudioBuffer) -> f64 {
    let n = a.samples.len();
    let m = &a.samples[n / 4..3 * n / 4];
    (m.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / m.len() as f64).sqrt()
}

#[test]
fn tempo_changes_length_but_not_pitch() {
    let a = sine(R, 2, 440.0, 0.5, 2 * R as usize);
    for tempo in [0.5, 0.8, 1.25, 2.0] {
        let b = change(&a, tempo, 0.0);
        assert_eq!(b.frames(), (2.0 * R as f64 / tempo).round() as usize, "length at tempo {tempo}");
        let f = freq(&b, 0);
        assert!((f / 440.0 - 1.0).abs() < 0.005, "pitch kept at tempo {tempo}: {f}");
        let l = 20.0 * (rms(&b) / rms(&a)).log10();
        assert!(l.abs() < 1.0, "level kept at tempo {tempo}: {l:.2} dB");
    }
}

#[test]
fn pitch_shifts_by_the_semitone_ratio_and_keeps_length() {
    let a = sine(R, 2, 440.0, 0.5, 2 * R as usize);
    for st in [-12.0f32, -5.0, 3.0, 7.0, 12.0] {
        let b = change(&a, 1.0, st);
        assert_eq!(b.frames(), a.frames());
        let want = 440.0 * 2f64.powf(st as f64 / 12.0);
        let f = freq(&b, 1);
        assert!((f / want - 1.0).abs() < 0.005, "{st} semitones: {f} vs {want}");
    }
    // Both at once.
    let b = change(&a, 1.5, 12.0);
    assert_eq!(b.frames(), (a.frames() as f64 / 1.5).round() as usize);
    assert!((freq(&b, 0) / 880.0 - 1.0).abs() < 0.005);
}

#[test]
fn no_change_is_bit_exact_and_limits_hold() {
    let a = sine(R, 1, 1000.0, 0.3, R as usize);
    assert_eq!(change(&a, 1.0, 0.0).samples, a.samples);
    assert_eq!(change(&a, 100.0, 0.0).frames(), a.frames() / 4, "tempo capped at 4x");
    assert_eq!(change(&a, f64::NAN, 0.0).samples, a.samples);
    assert_eq!(change(&AudioBuffer::new(R, 2, vec![]), 2.0, 3.0).frames(), 0);
}
