//! Decoded audio held in memory: interleaved 32-bit float at one sample rate.

#[derive(Clone, Debug, PartialEq)]
pub struct AudioBuffer {
    pub rate: u32,
    pub channels: u16,
    /// Interleaved samples: frame 0 channel 0, frame 0 channel 1, frame 1 channel 0, ...
    pub samples: Vec<f32>,
}

impl AudioBuffer {
    pub fn new(rate: u32, channels: u16, samples: Vec<f32>) -> AudioBuffer {
        assert!(channels > 0, "audio needs at least one channel");
        assert!(samples.len().is_multiple_of(channels as usize), "samples must be whole frames");
        AudioBuffer { rate, channels, samples }
    }

    pub fn silent(rate: u32, channels: u16, frames: usize) -> AudioBuffer {
        AudioBuffer::new(rate, channels, vec![0.0; frames * channels as usize])
    }

    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels as usize
    }

    pub fn seconds(&self) -> f64 {
        self.frames() as f64 / self.rate.max(1) as f64
    }

    #[inline]
    pub fn sample(&self, frame: usize, ch: usize) -> f32 {
        let c = self.channels as usize;
        self.samples[frame * c + ch.min(c - 1)]
    }

    /// One channel, or the average of all channels when ch is None.
    pub fn channel(&self, ch: Option<usize>) -> Vec<f32> {
        let c = self.channels as usize;
        match ch {
            Some(ch) => self.samples.chunks_exact(c).map(|f| f[ch.min(c - 1)]).collect(),
            None => self.samples.chunks_exact(c).map(|f| f.iter().sum::<f32>() / c as f32).collect(),
        }
    }

    /// A copy of frames [start, start + len), clamped to the buffer.
    pub fn slice(&self, start: usize, len: usize) -> AudioBuffer {
        let c = self.channels as usize;
        let s = start.min(self.frames());
        let e = (start + len).min(self.frames());
        AudioBuffer::new(self.rate, self.channels, self.samples[s * c..e * c].to_vec())
    }

    pub fn peak(&self) -> f32 {
        self.samples.iter().fold(0.0f32, |m, s| m.max(s.abs()))
    }
}

/// Decibels to a linear gain, and back.
#[inline]
pub fn db_to_gain(db: f32) -> f32 {
    if db <= -120.0 { 0.0 } else { 10f32.powf(db / 20.0) }
}

#[inline]
pub fn gain_to_db(g: f32) -> f32 {
    if g <= 1e-6 { -120.0 } else { 20.0 * g.log10() }
}

/// A test tone: a sine of freq Hz at amp (linear), on every channel.
pub fn sine(rate: u32, channels: u16, freq: f32, amp: f32, frames: usize) -> AudioBuffer {
    let mut s = Vec::with_capacity(frames * channels as usize);
    for i in 0..frames {
        let v = amp * (2.0 * std::f64::consts::PI * freq as f64 * i as f64 / rate as f64).sin() as f32;
        for _ in 0..channels {
            s.push(v);
        }
    }
    AudioBuffer::new(rate, channels, s)
}
