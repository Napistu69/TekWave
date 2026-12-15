//! Tempo and pitch change with Signalsmith Stretch (MIT, C++ compiled into the app; its Rust
//! wrapper's bindgen step runs only at build time).
use tekwave_core::audio::AudioBuffer;

/// Speed and pitch limits the window offers.
pub const TEMPO: (f64, f64) = (0.25, 4.0);
pub const SEMITONES: (f32, f32) = (-24.0, 24.0);

/// Play audio at tempo times the speed (2.0 = twice as fast, half as long) and shift its pitch
/// by semitones, independently. Returns the new audio; its length is frames / tempo.
pub fn change(audio: &AudioBuffer, tempo: f64, semitones: f32) -> AudioBuffer {
    let tempo = if tempo.is_finite() { tempo.clamp(TEMPO.0, TEMPO.1) } else { 1.0 };
    let semitones = if semitones.is_finite() { semitones.clamp(SEMITONES.0, SEMITONES.1) } else { 0.0 };
    let ch = audio.channels.max(1) as usize;
    let out_frames = (audio.frames() as f64 / tempo).round() as usize;
    if (tempo - 1.0).abs() < 1e-9 && semitones == 0.0 {
        return audio.clone();
    }
    let mut s = signalsmith_stretch::Stretch::preset_default(ch as u32, audio.rate);
    s.set_transpose_factor_semitones(semitones, None);
    let mut out = vec![0.0f32; out_frames * ch];
    if audio.frames() > 0 && out_frames > 0 {
        s.exact(&audio.samples, &mut out);
    }
    AudioBuffer::new(audio.rate, audio.channels, out)
}
