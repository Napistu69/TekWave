//! Offline clean-up tools: DC removal, invert, truncate silence and speech noise reduction.
use tekwave_core::audio::AudioBuffer;
use tekwave_dsp::{denoise, ops};

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
    }
}
#[test]
fn remove_dc_and_invert() {
    let rate = 48000;
    let clean: Vec<f32> = (0..48000).flat_map(|i| { let s = (i as f32 * 0.05).sin() * 0.5; [s, -s] }).collect();
    let mut a = AudioBuffer::new(rate, 2, clean.iter().enumerate().map(|(i, v)| v + if i % 2 == 0 { 0.3 } else { -0.1 }).collect());
    ops::remove_dc(&mut a);
    for c in 0..2 {
        let mean = a.samples.iter().skip(c).step_by(2).map(|v| *v as f64).sum::<f64>() / 48000.0;
        assert!(mean.abs() < 1e-6, "channel {c} mean {mean}");
    }
    let clean_mean = clean.iter().step_by(2).map(|v| *v as f64).sum::<f64>() / 48000.0;
    assert!(a.samples.iter().step_by(2).zip(clean.iter().step_by(2)).all(|(x, y)| ((*x as f64) - (*y as f64 - clean_mean)).abs() < 1e-5), "the sound itself is unchanged");
    let before = a.samples.clone();
    ops::invert(&mut a);
    assert!(a.samples.iter().zip(&before).all(|(x, y)| *x == -*y));
    ops::invert(&mut a);
    assert_eq!(a.samples, before, "inverting twice is a no-op");
}

#[test]
fn truncate_silence_shortens_only_long_pauses() {
    let rate = 48000u32;
    let tone = |n: usize| -> Vec<f32> { (0..n).map(|i| 0.5 * (i as f32 * 0.07).sin().signum()).collect() };
    let mut x = tone(24000);
    x.extend(vec![0.0001; 48000]); // 1.0 s pause at -80 dBFS
    x.extend(tone(24000));
    x.extend(vec![0.0; 4800]); // 0.1 s pause, shorter than the minimum
    x.extend(tone(24000));
    let mut a = AudioBuffer::new(rate, 1, x.clone());
    let removed = ops::truncate_silence(&mut a, -60.0, 500.0, 200.0);
    assert_eq!(removed, 48000 - 9600, "the long pause becomes 200 ms");
    assert_eq!(a.frames(), x.len() - removed);
    assert_eq!(&a.samples[..24000], &x[..24000]);
    assert_eq!(&a.samples[a.frames() - 24000 - 4800..], &x[x.len() - 24000 - 4800..], "the short pause and the last tone are untouched");
}

/// A syllable-like test voice: 140 Hz pulses through two decaying resonances, in bursts with
/// real gaps (60 percent on, 40 percent silent) so the noise left in the pauses can be measured.
fn talk(rate: u32, secs: usize) -> Vec<f32> {
    (0..rate as usize * secs)
        .map(|i| {
            let t = i as f32 / rate as f32;
            let env = (0.5 - 0.5 * (std::f32::consts::TAU * 3.0 * t).cos()) * if (t * 1.3).fract() < 0.6 { 1.0 } else { 0.0 };
            let p = (t * 140.0).fract();
            env * 0.3 * ((p * std::f32::consts::TAU * 5.0).sin() * (-p * 6.0).exp() + 0.5 * (p * std::f32::consts::TAU * 8.5).sin() * (-p * 8.0).exp())
        })
        .collect()
}

/// Investigation (Dec 14, 2026): on noise alone, RNNoise's result swings from about 5 to 47 dB
/// with the random seed at every sample rate (its voice detector decides how hard to cut), so a
/// single noise-only run said nothing about 44.1 kHz. With speech present the result is steady:
/// across 6 seeds, speech-to-noise improved 5.8 -> 13.0 dB at 44.1k, 13.2 at 48k, 13.6 at 96k,
/// and noise in the pauses fell 18-19 dB (44.1k), 20-21 dB (48k), 22 dB (96k).
#[test]
fn noise_reduction_improves_speech_to_noise_at_every_rate_and_keeps_timing() {
    for rate in [44100u32, 48000, 96000] {
        let r = rate as usize;
        let v = talk(rate, 4);
        for seed in [7u64, 8, 9] {
            let mut rng = Rng(seed);
            let n: Vec<f32> = (0..4 * r).map(|_| 0.03 * rng.next()).collect();
            let x: Vec<f32> = v.iter().zip(&n).map(|(a, b)| a + b).collect();
            let out = denoise::denoise(&AudioBuffer::new(rate, 1, x), 1.0).unwrap();
            assert_eq!(out.frames(), 4 * r, "same length at {rate} Hz");
            let err: Vec<f32> = out.samples.iter().zip(&v).map(|(a, b)| a - b).collect();
            let gain = 20.0 * (rms(&n[r..]) / rms(&err[r..])).log10();
            let gaps: Vec<usize> = (r..4 * r).filter(|i| v[*i] == 0.0).collect();
            let pick = |s: &[f32]| (gaps.iter().map(|i| (s[*i] as f64).powi(2)).sum::<f64>() / gaps.len() as f64).sqrt();
            let gap_cut = 20.0 * (pick(&n) / pick(&out.samples)).log10();
            println!("{rate} Hz seed {seed}: speech-to-noise +{gain:.1} dB, pauses -{gap_cut:.1} dB");
            assert!(gain > 6.0, "{rate} Hz seed {seed}: only +{gain:.1} dB");
            assert!(gap_cut > 15.0, "{rate} Hz seed {seed}: pauses only -{gap_cut:.1} dB");
            // Timing: the voice is not shifted.
            let corr = |lag: i64| -> f64 { (r..2 * r).map(|i| v[i] as f64 * out.samples[(i as i64 + lag) as usize] as f64).sum() };
            let best = (-40i64..=40).max_by(|a, b| corr(*a).total_cmp(&corr(*b))).unwrap();
            assert!(best.abs() <= 1, "voice moved by {best} samples at {rate} Hz");
        }
    }
}

#[test]
fn noise_reduction_mix_zero_is_untouched_and_stereo_is_per_channel() {
    let mut rng = Rng(3);
    let x: Vec<f32> = (0..96000).map(|_| 0.02 * rng.next()).collect();
    let a = AudioBuffer::new(48000, 2, x.clone());
    assert_eq!(denoise::denoise(&a, 0.0).unwrap().samples, x);
    let out = denoise::denoise(&a, 1.0).unwrap();
    assert_eq!(out.channels, 2);
    assert_eq!(out.samples.len(), x.len());
    assert_eq!(denoise::denoise(&a, 1.0).unwrap().samples, out.samples, "repeatable");
}
