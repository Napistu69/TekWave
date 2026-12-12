//! Waveform pyramids: min, max and RMS per bucket of samples, at several bucket sizes, so
//! any zoom level on a 4K screen is drawn from a few thousand numbers instead of millions.
use crate::audio::AudioBuffer;

/// Smallest bucket, and the factor between levels (16, 64, 256, 1024, ...).
pub const BASE_BUCKET: usize = 16;
pub const FACTOR: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Bin {
    pub min: f32,
    pub max: f32,
    /// Sum of squares over the bucket (RMS is derived when queried).
    pub sum_sq: f32,
    pub count: u32,
}

impl Bin {
    fn empty() -> Bin {
        Bin { min: f32::INFINITY, max: f32::NEG_INFINITY, sum_sq: 0.0, count: 0 }
    }
    fn add(&mut self, v: f32) {
        self.min = self.min.min(v);
        self.max = self.max.max(v);
        self.sum_sq += v * v;
        self.count += 1;
    }
    fn merge(&mut self, o: &Bin) {
        if o.count == 0 {
            return;
        }
        self.min = self.min.min(o.min);
        self.max = self.max.max(o.max);
        self.sum_sq += o.sum_sq;
        self.count += o.count;
    }
    pub fn rms(&self) -> f32 {
        if self.count == 0 { 0.0 } else { (self.sum_sq / self.count as f32).sqrt() }
    }
}

#[derive(Clone, Debug)]
pub struct Level {
    pub bucket: usize,
    pub bins: Vec<Bin>,
}

/// One pyramid per channel.
#[derive(Clone, Debug)]
pub struct Peaks {
    pub frames: usize,
    pub channels: Vec<Vec<Level>>,
}

/// What the timeline draws for one pixel column: (min, max, rms).
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct Column {
    pub min: f32,
    pub max: f32,
    pub rms: f32,
}

impl Peaks {
    pub fn build(audio: &AudioBuffer) -> Peaks {
        let c = audio.channels as usize;
        let frames = audio.frames();
        let mut channels = Vec::with_capacity(c);
        for ch in 0..c {
            let mut base = Vec::with_capacity(frames / BASE_BUCKET + 1);
            let mut bin = Bin::empty();
            for f in 0..frames {
                bin.add(audio.samples[f * c + ch]);
                if bin.count as usize == BASE_BUCKET {
                    base.push(bin);
                    bin = Bin::empty();
                }
            }
            if bin.count > 0 {
                base.push(bin);
            }
            let mut levels = vec![Level { bucket: BASE_BUCKET, bins: base }];
            while levels.last().is_some_and(|l| l.bins.len() > 1) {
                let prev = levels.last().expect("non-empty");
                let bins: Vec<Bin> = prev
                    .bins
                    .chunks(FACTOR)
                    .map(|ch| {
                        let mut b = Bin::empty();
                        for x in ch {
                            b.merge(x);
                        }
                        b
                    })
                    .collect();
                let bucket = prev.bucket * FACTOR;
                levels.push(Level { bucket, bins });
            }
            channels.push(levels);
        }
        Peaks { frames, channels }
    }

    /// One Column per pixel for frames [start, end) of a channel. Below one bucket per column the
    /// raw samples are read, so zooming right in shows the real wave.
    pub fn query(&self, audio: &AudioBuffer, ch: usize, start: usize, end: usize, columns: usize) -> Vec<Column> {
        let end = end.min(self.frames);
        if columns == 0 || start >= end || self.channels.is_empty() {
            return vec![Column { min: 0.0, max: 0.0, rms: 0.0 }; columns];
        }
        let ch = ch.min(self.channels.len() - 1);
        let span = (end - start) as f64;
        let per_col = span / columns as f64;
        let levels = &self.channels[ch];
        let level = levels.iter().rev().find(|l| (l.bucket as f64) <= per_col);
        let nch = audio.channels as usize;
        (0..columns)
            .map(|i| {
                let s = start + (i as f64 * per_col).floor() as usize;
                let e = (start + ((i + 1) as f64 * per_col).ceil() as usize).min(end).max(s + 1).min(self.frames);
                let mut b = Bin::empty();
                match level {
                    Some(l) => {
                        let bs = s / l.bucket;
                        let be = e.div_ceil(l.bucket).min(l.bins.len());
                        for x in &l.bins[bs.min(be)..be] {
                            b.merge(x);
                        }
                    }
                    None => {
                        for f in s..e {
                            b.add(audio.samples[f * nch + ch]);
                        }
                    }
                }
                if b.count == 0 {
                    Column { min: 0.0, max: 0.0, rms: 0.0 }
                } else {
                    Column { min: b.min, max: b.max, rms: b.rms() }
                }
            })
            .collect()
    }
}
