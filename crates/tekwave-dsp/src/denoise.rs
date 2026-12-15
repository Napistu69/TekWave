//! Speech noise reduction with nnnoiseless (a Rust port of Xiph's RNNoise, BSD-3-Clause).
//! RNNoise works on 48 kHz mono in 480-sample frames, so each channel is resampled to 48 kHz
//! (rubato, FFT), denoised, resampled back and lined up with the original. Offline only.
use nnnoiseless::DenoiseState;
use rubato::{Fft, FixedSync, Resampler};
use tekwave_core::audio::AudioBuffer;

const RATE: usize = 48000;
const FRAME: usize = DenoiseState::FRAME_SIZE;
/// RNNoise's own delay: output frame n holds input frame n - 1.
pub const LATENCY: usize = FRAME;

fn resample(x: &[f32], from: usize, to: usize) -> Result<Vec<f32>, String> {
    if from == to || x.is_empty() {
        return Ok(x.to_vec());
    }
    let mut r = Fft::<f32>::new(from, to, 1024, 1, FixedSync::Input).map_err(|e| format!("Resampler: {e}"))?;
    let input = rubato::audioadapter_buffers::direct::InterleavedSlice::new(x, 1, x.len()).map_err(|e| format!("Resampler: {e}"))?;
    let out = r.process_all(&input, x.len(), None).map_err(|e| format!("Resampler: {e}"))?;
    Ok(out.take_data())
}

/// Denoise one 48 kHz mono signal; the result has the same length and timing.
pub fn denoise_48k(x: &[f32]) -> Vec<f32> {
    let mut st = DenoiseState::new();
    let mut out = Vec::with_capacity(x.len() + 2 * FRAME);
    let mut inb = [0f32; FRAME];
    let mut outb = [0f32; FRAME];
    let mut pos = 0;
    // Run one extra frame of silence so the last real frame comes out.
    while pos < x.len() + LATENCY {
        for (i, v) in inb.iter_mut().enumerate() {
            *v = x.get(pos + i).copied().unwrap_or(0.0) * 32768.0;
        }
        st.process_frame(&mut outb, &inb);
        out.extend(outb.iter().map(|v| v / 32768.0));
        pos += FRAME;
    }
    out.drain(..LATENCY);
    out.truncate(x.len());
    out
}

/// Reduce background noise in speech. mix 1.0 = fully processed, 0.0 = untouched.
pub fn denoise(audio: &AudioBuffer, mix: f32) -> Result<AudioBuffer, String> {
    let mix = if mix.is_finite() { mix.clamp(0.0, 1.0) } else { 1.0 };
    let ch = audio.channels as usize;
    let frames = audio.frames();
    let mut out = audio.samples.clone();
    if mix == 0.0 || frames == 0 {
        return Ok(audio.clone());
    }
    for c in 0..ch {
        let x: Vec<f32> = audio.samples.iter().skip(c).step_by(ch).copied().collect();
        let up = resample(&x, audio.rate as usize, RATE)?;
        let clean = denoise_48k(&up);
        let mut back = resample(&clean, RATE, audio.rate as usize)?;
        back.resize(frames, 0.0);
        for (f, v) in back.iter().enumerate() {
            let o = &mut out[f * ch + c];
            *o = mix * v + (1.0 - mix) * *o;
        }
    }
    Ok(AudioBuffer::new(audio.rate, audio.channels, out))
}
