//! Dither: the size and colour of the rounding error, checked against the textbook numbers.
use tekwave_core::audio::AudioBuffer;
use tekwave_io::export::to_int_with;
use tekwave_io::Dither;

const MAX16: f64 = 32767.0;

/// Rounding error in LSBs (output minus input) for a quiet 16-bit signal.
fn error(d: Dither, n: usize) -> Vec<f64> {
    let x: Vec<f32> = (0..n).map(|i| (0.001 * (i as f64 * 0.0731).sin()) as f32).collect();
    to_int_with(&x, 16, 1, d).iter().zip(&x).map(|(&q, &s)| q as f64 - s as f64 * MAX16).collect()
}
fn var(e: &[f64]) -> f64 {
    let m = e.iter().sum::<f64>() / e.len() as f64;
    e.iter().map(|v| (v - m).powi(2)).sum::<f64>() / e.len() as f64
}
/// Power of a boxcar (length L) average: keeps roughly the band below rate / L.
fn low_band(e: &[f64], l: usize) -> f64 {
    let avg: Vec<f64> = e.windows(l).step_by(l / 4).map(|w| w.iter().sum::<f64>() / l as f64).collect();
    var(&avg)
}

#[test]
fn tpdf_error_has_the_textbook_power_and_no_bias() {
    let e = error(Dither::Tpdf, 1 << 18);
    // Rounding (1/12) plus triangular noise (1/6) = 1/4 LSB^2.
    assert!((var(&e) - 0.25).abs() < 0.01, "{}", var(&e));
    assert!((e.iter().sum::<f64>() / e.len() as f64).abs() < 0.01, "no DC bias");
}

#[test]
fn shaped_dither_moves_the_noise_out_of_the_low_band() {
    let (t, s) = (error(Dither::Tpdf, 1 << 18), error(Dither::Shaped, 1 << 18));
    // Total power: (1 - z^-1)^2 has taps 1, -2, 1, so white error power times 1 + 4 + 1 = 6.
    let ratio = var(&s) / var(&t);
    assert!((ratio - 6.0).abs() < 0.5, "total noise x6: {ratio}");
    // Low band: a 256-long average of a second difference telescopes to its ends, so its power
    // is 4/256^2 of the white error's, against 1/256 for plain TPDF: 64 times (18 dB) lower.
    let low = 10.0 * (low_band(&s, 256) / low_band(&t, 256)).log10();
    assert!(low < -15.0, "shaped noise below ~190 Hz is {low:.1} dB vs TPDF");
    assert!((s.iter().sum::<f64>() / s.len() as f64).abs() < 0.01, "no DC bias");
}

#[test]
fn shaping_keeps_channels_apart_and_survives_clipping() {
    // Left silent, right loud: left must get only its own dither, never the right's error.
    let n = 1 << 14;
    let st: Vec<f32> = (0..n).flat_map(|i| [0.0, 0.9 * ((i as f32) * 0.3).sin()]).collect();
    let q = to_int_with(&st, 16, 2, Dither::Shaped);
    let left_peak = q.iter().step_by(2).map(|v| v.abs()).max().unwrap();
    assert!(left_peak <= 6, "silent left stays within a few LSB: {left_peak}");
    // Hard clipping for a while, then a quiet signal: the error loop settles back to small noise.
    let mut x = vec![1.5f32; 4000];
    x.extend((0..20000).map(|i| (0.001 * (i as f64 * 0.05).sin()) as f32));
    let q = to_int_with(&x, 16, 1, Dither::Shaped);
    let tail: Vec<f64> = q[5000..].iter().zip(&x[5000..]).map(|(&a, &b)| a as f64 - b as f64 * MAX16).collect();
    assert!(tail.iter().all(|v| v.abs() <= 8.0), "settles after clipping");
}

#[test]
fn no_dither_is_plain_rounding_and_files_round_trip() {
    let x: Vec<f32> = (-50..50).map(|i| i as f32 / MAX16 as f32).collect();
    assert_eq!(to_int_with(&x, 16, 1, Dither::None), (-50..50).collect::<Vec<i32>>());
    let d = tempfile::tempdir().unwrap();
    let a = AudioBuffer::new(48000, 2, (0..96000).map(|i| (0.5 * (i as f64 * 0.01).sin()) as f32).collect());
    for (f, ext) in [(tekwave_io::ExportFormat::Wav16, "wav"), (tekwave_io::ExportFormat::Flac16, "flac")] {
        let p = d.path().join(format!("s.{ext}"));
        tekwave_io::export_with(&a, &p, f, None, Dither::Shaped).unwrap();
        let b = tekwave_io::decode_file(&p).unwrap();
        assert_eq!(b.frames(), a.frames());
        let worst = a.samples.iter().zip(&b.samples).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
        assert!(worst < 8.0 / 32767.0, "{ext}: {worst}");
    }
    assert_eq!(Dither::parse("Shaped"), Some(Dither::Shaped));
    assert_eq!(Dither::default(), Dither::Tpdf);
}
