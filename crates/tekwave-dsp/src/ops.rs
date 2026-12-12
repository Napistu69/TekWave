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
