//! Auto duck: lower one sound (music) wherever another (a voice) is talking.
//!
//! Written from the plain description of the job, not from any other program's code:
//! 1. Split the control signal into 10 ms blocks and mark a block "talking" when its RMS is above
//!    the threshold.
//! 2. Join talking stretches separated by less than min_pause_ms, so the music doesn't bob up
//!    between words.
//! 3. Build a gain curve in dB: duck_db during talk, a straight-line ramp down over fade_down_ms
//!    that ends where the talk starts, and a ramp back up over fade_up_ms that starts where it ends.
//!    Where ramps of neighbouring stretches overlap, the lower gain wins.

use tekwave_core::audio::AudioBuffer;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Duck {
    /// How far to lower the music while the control talks (negative dB).
    pub duck_db: f32,
    /// Control level (RMS, dBFS) that counts as talking.
    pub threshold_db: f32,
    pub fade_down_ms: f32,
    pub fade_up_ms: f32,
    /// Gaps in the talk shorter than this keep the music down.
    pub min_pause_ms: f32,
}

impl Default for Duck {
    fn default() -> Duck {
        Duck { duck_db: -12.0, threshold_db: -30.0, fade_down_ms: 500.0, fade_up_ms: 500.0, min_pause_ms: 1000.0 }
    }
}

impl Duck {
    pub fn clamped(self) -> Duck {
        Duck {
            duck_db: self.duck_db.clamp(-60.0, 0.0),
            threshold_db: self.threshold_db.clamp(-80.0, 0.0),
            fade_down_ms: self.fade_down_ms.clamp(0.0, 10_000.0),
            fade_up_ms: self.fade_up_ms.clamp(0.0, 10_000.0),
            min_pause_ms: self.min_pause_ms.clamp(0.0, 10_000.0),
        }
    }
}

/// The talking stretches of a mono control signal, as [start, end) frames.
pub fn talk_regions(control: &[f32], rate: u32, d: &Duck) -> Vec<(usize, usize)> {
    let block = (rate as usize / 100).max(1);
    let thr = 10f32.powf(d.threshold_db / 20.0);
    let gap = (d.min_pause_ms.max(0.0) / 1000.0 * rate as f32).round() as usize;
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (i, b) in control.chunks(block).enumerate() {
        let rms = (b.iter().map(|v| v * v).sum::<f32>() / b.len() as f32).sqrt();
        if rms <= thr {
            continue;
        }
        let (s, e) = (i * block, i * block + b.len());
        match out.last_mut() {
            Some(last) if s - last.1 < gap.max(1) || s == last.1 => last.1 = e,
            _ => out.push((s, e)),
        }
    }
    out
}

/// The duck gain in dB for every frame (len frames long).
pub fn gain_curve(regions: &[(usize, usize)], len: usize, rate: u32, d: &Duck) -> Vec<f32> {
    let ms = |x: f32| (x.max(0.0) / 1000.0 * rate as f32).round() as usize;
    let (down, up) = (ms(d.fade_down_ms), ms(d.fade_up_ms));
    let mut g = vec![0f32; len];
    let mut put = |f: usize, v: f32| {
        if f < len && v < g[f] {
            g[f] = v;
        }
    };
    for &(s, e) in regions {
        for f in s.saturating_sub(down)..s {
            put(f, d.duck_db * (f + down - s + 1) as f32 / (down + 1) as f32);
        }
        for f in s..e.min(len) {
            put(f, d.duck_db);
        }
        for f in e..(e + up).min(len) {
            put(f, d.duck_db * (1.0 - (f - e + 1) as f32 / (up + 1) as f32));
        }
    }
    g
}

/// Lower audio wherever control (mono, same rate, aligned frame for frame) is talking.
/// Returns how many talking stretches were found.
pub fn auto_duck(audio: &mut AudioBuffer, control: &[f32], d: &Duck) -> usize {
    let d = d.clamped();
    let regions = talk_regions(control, audio.rate, &d);
    let curve = gain_curve(&regions, audio.frames(), audio.rate, &d);
    let ch = audio.channels as usize;
    for (frame, db) in audio.samples.chunks_mut(ch.max(1)).zip(curve) {
        if db < 0.0 {
            let k = 10f32.powf(db / 20.0);
            frame.iter_mut().for_each(|v| *v *= k);
        }
    }
    regions.len()
}
