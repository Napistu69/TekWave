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
/// A voice-like test sound: a 140 Hz pulse train through two resonances (vowel formants), with
/// a slow syllable envelope.
fn voice(rate: u32, secs: f32) -> Vec<f32> {
    let n = (rate as f32 * secs) as usize;
    let mut y = vec![0f32; n];
    let (mut a1, mut a2) = ([0f64; 2], [0f64; 2]);
    let reson = |f: f64, bw: f64| {
        let r = (-std::f64::consts::PI * bw / rate as f64).exp();
        (2.0 * r * (2.0 * std::f64::consts::PI * f / rate as f64).cos(), -r * r)
    };
    let (c1, c2) = (reson(700.0, 90.0), reson(1200.0, 110.0));
    let period = (rate as f64 / 140.0) as usize;
    for (i, v) in y.iter_mut().enumerate() {
        let x = if i % period == 0 { 1.0 } else { 0.0 };
        let s1 = x + c1.0 * a1[0] + c1.1 * a1[1];
        a1 = [s1, a1[0]];
        let s2 = s1 + c2.0 * a2[0] + c2.1 * a2[1];
        a2 = [s2, a2[0]];
        let env = (0.5 - 0.5 * (2.0 * std::f64::consts::PI * 3.0 * i as f64 / rate as f64).cos()) as f32;
        *v = s2 as f32 * env;
    }
    let peak = y.iter().fold(0f32, |m, v| m.max(v.abs()));
    y.iter_mut().for_each(|v| *v *= 0.5 / peak);
    y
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

#[test]
fn noise_reduction_cuts_steady_noise_keeps_length_and_timing() {
    for rate in [44100u32, 48000, 96000] {
        let mut rng = Rng(7);
        let n = rate as usize * 3;
        let noise: Vec<f32> = (0..n).map(|_| 0.03 * rng.next()).collect();
        let a = AudioBuffer::new(rate, 1, noise.clone());
        let out = denoise::denoise(&a, 1.0).unwrap();
        assert_eq!(out.frames(), n, "same length at {rate} Hz");
        let cut = 20.0 * (rms(&noise[rate as usize..]) / rms(&out.samples[rate as usize..])).log10();
        println!("{rate} Hz: steady noise reduced by {cut:.1} dB");
        assert!(cut > 6.0, "noise only reduced by {cut:.1} dB at {rate} Hz");

        // Voice plus noise: the voice stays lined up with the original (no added delay).
        let v = voice(rate, 3.0);
        let mixed: Vec<f32> = v.iter().zip(&noise).map(|(a, b)| a + 0.3 * b).collect();
        let out = denoise::denoise(&AudioBuffer::new(rate, 1, mixed), 1.0).unwrap();
        let corr = |lag: i64| -> f64 { (rate as usize..2 * rate as usize).map(|i| v[i] as f64 * out.samples[(i as i64 + lag) as usize] as f64).sum() };
        let best = (-40i64..=40).max_by(|a, b| corr(*a).total_cmp(&corr(*b))).unwrap();
        println!("{rate} Hz: voice lag after denoise {best} samples");
        assert!(best.abs() <= 1, "voice moved by {best} samples at {rate} Hz");
        assert!(rms(&out.samples) > 0.3 * rms(&v), "the voice survives");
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
