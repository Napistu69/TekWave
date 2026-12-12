//! Spectrogram tiles: a short-time Fourier transform (Hann window) computed with realfft,
//! turned into 0..255 brightness values the timeline paints as an image.
use realfft::RealFftPlanner;

use crate::audio::AudioBuffer;

#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct SpecOptions {
    pub fft_size: usize,
    /// Rows in the tile (frequency axis), top row = highest frequency.
    pub rows: usize,
    /// Log frequency scale (more room for voices) instead of linear.
    pub log_scale: bool,
    /// Quietest level shown, in dB (everything below is black).
    pub floor_db: f32,
}

impl Default for SpecOptions {
    fn default() -> Self {
        SpecOptions { fft_size: 2048, rows: 128, log_scale: true, floor_db: -96.0 }
    }
}

pub struct Tile {
    pub columns: usize,
    pub rows: usize,
    /// rows * columns bytes, row-major, row 0 at the top (highest frequency).
    pub data: Vec<u8>,
}

/// Frequency (Hz) shown by a tile row.
pub fn row_freq(row: usize, rows: usize, rate: u32, log_scale: bool) -> f32 {
    let nyq = rate as f32 / 2.0;
    let t = 1.0 - (row as f32 + 0.5) / rows as f32;
    if log_scale {
        let lo = 20.0f32;
        lo * (nyq / lo).powf(t)
    } else {
        t * nyq
    }
}

/// A tile for frames [start, end), mono (channels averaged), one column per pixel.
pub fn tile(audio: &AudioBuffer, start: usize, end: usize, columns: usize, opts: SpecOptions) -> Tile {
    let n = opts.fft_size.clamp(64, 16384).next_power_of_two();
    let rows = opts.rows.clamp(8, 1024);
    let mut data = vec![0u8; rows * columns];
    let frames = audio.frames();
    let end = end.min(frames);
    if columns == 0 || start >= end {
        return Tile { columns, rows, data };
    }
    let mono = audio.channel(None);
    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(n);
    let mut input = fft.make_input_vec();
    let mut spectrum = fft.make_output_vec();
    let window: Vec<f32> = (0..n).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / n as f32).cos()).collect();
    // Hann window has a coherent gain of 0.5, so a full-scale sine reads 0 dB.
    let norm = 2.0 / (n as f32 * 0.5);
    let bins = n / 2 + 1;
    let row_bins: Vec<(usize, usize)> = (0..rows)
        .map(|r| {
            let f_hi = edge_freq(r, rows, audio.rate, opts.log_scale);
            let f_lo = edge_freq(r + 1, rows, audio.rate, opts.log_scale);
            let b_lo = ((f_lo / audio.rate as f32) * n as f32).floor().max(0.0) as usize;
            let b_hi = ((f_hi / audio.rate as f32) * n as f32).ceil() as usize;
            (b_lo.min(bins - 1), b_hi.clamp(b_lo + 1, bins))
        })
        .collect();
    let span = (end - start) as f64;
    let floor = opts.floor_db.min(-10.0);
    for col in 0..columns {
        let centre = start as f64 + (col as f64 + 0.5) * span / columns as f64;
        let s = centre as i64 - (n / 2) as i64;
        for (i, x) in input.iter_mut().enumerate() {
            let idx = s + i as i64;
            *x = if idx >= 0 && (idx as usize) < frames { mono[idx as usize] * window[i] } else { 0.0 };
        }
        if fft.process(&mut input, &mut spectrum).is_err() {
            continue;
        }
        for (r, &(lo, hi)) in row_bins.iter().enumerate() {
            let mag = spectrum[lo..hi].iter().map(|c| c.norm()).fold(0.0f32, f32::max) * norm;
            let db = if mag > 1e-9 { 20.0 * mag.log10() } else { -200.0 };
            let v = ((db - floor) / -floor).clamp(0.0, 1.0);
            data[r * columns + col] = (v * 255.0).round() as u8;
        }
    }
    Tile { columns, rows, data }
}

fn edge_freq(edge: usize, rows: usize, rate: u32, log_scale: bool) -> f32 {
    let nyq = rate as f32 / 2.0;
    let t = 1.0 - edge as f32 / rows as f32;
    if log_scale {
        let lo = 20.0f32;
        if edge >= rows { 0.0 } else { lo * (nyq / lo).powf(t) }
    } else {
        t * nyq
    }
}
