//! Whole-buffer operations used by "Apply" (which writes a new audio file; the old one stays).
use tekwave_core::audio::{db_to_gain, AudioBuffer};

pub fn gain(audio: &mut AudioBuffer, db: f32) {
    let g = db_to_gain(db);
    for s in audio.samples.iter_mut() {
        *s *= g;
    }
}

/// Play backwards (frames reversed, channels kept in place).
pub fn reverse(audio: &mut AudioBuffer) {
    let c = audio.channels as usize;
    let n = audio.frames();
    for i in 0..n / 2 {
        let j = n - 1 - i;
        for ch in 0..c {
            audio.samples.swap(i * c + ch, j * c + ch);
        }
    }
}

/// Make frames [start, end) silent.
pub fn silence(audio: &mut AudioBuffer, start: usize, end: usize) {
    let c = audio.channels as usize;
    let n = audio.frames();
    let (s, e) = (start.min(n), end.min(n));
    for v in &mut audio.samples[s * c..e * c] {
        *v = 0.0;
    }
}

/// Scale so the highest sample sits at db dBFS. Returns the gain used (dB), None for silence.
pub fn peak_normalize(audio: &mut AudioBuffer, db: f32) -> Option<f32> {
    let p = audio.peak();
    if p <= 1e-6 {
        return None;
    }
    let g = db_to_gain(db) / p;
    for s in audio.samples.iter_mut() {
        *s *= g;
    }
    Some(20.0 * g.log10())
}

/// Apply a fade over frames [0, len) (in) or the last len frames (out), baked into the audio.
pub fn bake_fade(audio: &mut AudioBuffer, edge: tekwave_core::project::Edge, len: usize, curve: tekwave_core::project::Curve) {
    let c = audio.channels as usize;
    let n = audio.frames();
    let len = len.min(n);
    for i in 0..len {
        let t = (i as f32 + 0.5) / len as f32;
        let (frame, g) = match edge {
            tekwave_core::project::Edge::In => (i, crate::fade::fade_in_gain(curve, t)),
            tekwave_core::project::Edge::Out => (n - len + i, crate::fade::fade_out_gain(curve, t)),
        };
        for ch in 0..c {
            audio.samples[frame * c + ch] *= g;
        }
    }
}

/// Remove DC offset: subtract each channel's average.
pub fn remove_dc(audio: &mut AudioBuffer) {
    let ch = audio.channels as usize;
    let frames = audio.frames();
    if frames == 0 {
        return;
    }
    for c in 0..ch {
        let mean = audio.samples.iter().skip(c).step_by(ch).map(|v| *v as f64).sum::<f64>() / frames as f64;
        audio.samples.iter_mut().skip(c).step_by(ch).for_each(|v| *v = (*v as f64 - mean) as f32);
    }
}

/// Flip the polarity of every sample.
pub fn invert(audio: &mut AudioBuffer) {
    audio.samples.iter_mut().for_each(|v| *v = -*v);
}

/// Shorten every quiet stretch (all channels below threshold_db for at least min_ms) to keep_ms,
/// keeping half of keep_ms at each end so the cut sits in the middle of the pause. Returns how
/// many frames were removed.
pub fn truncate_silence(audio: &mut AudioBuffer, threshold_db: f32, min_ms: f32, keep_ms: f32) -> usize {
    let ch = audio.channels as usize;
    let frames = audio.frames();
    let thr = 10f32.powf(threshold_db / 20.0);
    let ms = |x: f32| (x.max(0.0) / 1000.0 * audio.rate as f32).round() as usize;
    let (min_len, keep) = (ms(min_ms).max(1), ms(keep_ms).min(ms(min_ms)));
    let quiet = |f: usize| audio.samples[f * ch..(f + 1) * ch].iter().all(|v| v.abs() < thr);
    let mut out = Vec::with_capacity(audio.samples.len());
    let mut f = 0;
    while f < frames {
        if quiet(f) {
            let start = f;
            while f < frames && quiet(f) {
                f += 1;
            }
            let len = f - start;
            if len >= min_len {
                let head = keep / 2;
                out.extend_from_slice(&audio.samples[start * ch..(start + head) * ch]);
                out.extend_from_slice(&audio.samples[(f - (keep - head)) * ch..f * ch]);
            } else {
                out.extend_from_slice(&audio.samples[start * ch..f * ch]);
            }
        } else {
            out.extend_from_slice(&audio.samples[f * ch..(f + 1) * ch]);
            f += 1;
        }
    }
    let removed = frames - out.len() / ch.max(1);
    audio.samples = out;
    removed
}
