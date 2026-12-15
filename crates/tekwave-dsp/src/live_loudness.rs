//! Live loudness for the meter: momentary (400 ms) and short-term (3 s) LUFS as defined in
//! ITU-R BS.1770-4 and EBU Tech 3341, updated every 100 ms. No heap memory at all, so it can
//! run (and even be rebuilt) inside the audio callback.
//!
//! K-weighting is the standard's two filters: a high shelf (+4 dB above about 1.7 kHz, the head)
//! and a high-pass at about 38 Hz (RLB). BS.1770 lists their coefficients for 48 kHz only; for
//! other rates the same analog prototypes are mapped with the bilinear transform
//! (K = tan(pi f0 / fs)), the published derivation that reproduces the 48 kHz table exactly.
use crate::eq::Coeffs;
use crate::filters::Section;

const BLOCKS: usize = 30; // 3 s of 100 ms blocks

/// The two K-weighting sections for a sample rate.
pub fn k_weighting(rate: f64) -> [Coeffs; 2] {
    let (f0, g, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
    let k = (std::f64::consts::PI * f0 / rate).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let shelf = Coeffs {
        b0: (vh + vb * k / q + k * k) / a0,
        b1: 2.0 * (k * k - vh) / a0,
        b2: (vh - vb * k / q + k * k) / a0,
        a1: 2.0 * (k * k - 1.0) / a0,
        a2: (1.0 - k / q + k * k) / a0,
    };
    let (f0, q) = (38.13547087602444, 0.5003270373238773);
    let k = (std::f64::consts::PI * f0 / rate).tan();
    let a0 = 1.0 + k / q + k * k;
    let hp = Coeffs { b0: 1.0, b1: -2.0, b2: 1.0, a1: 2.0 * (k * k - 1.0) / a0, a2: (1.0 - k / q + k * k) / a0 };
    [shelf, hp]
}

#[derive(Clone, Debug)]
pub struct LiveLoudness {
    rate: u32,
    shelf: Section,
    hp: Section,
    block: usize,
    acc: f64,
    n: usize,
    blocks: [f64; BLOCKS],
    idx: usize,
    filled: usize,
}

impl LiveLoudness {
    pub fn new(rate: u32) -> LiveLoudness {
        let [s, h] = k_weighting(rate.max(1) as f64);
        LiveLoudness { rate, shelf: Section::new(s), hp: Section::new(h), block: (rate as usize / 10).max(1), acc: 0.0, n: 0, blocks: [0.0; BLOCKS], idx: 0, filled: 0 }
    }
    pub fn rate(&self) -> u32 {
        self.rate
    }
    pub fn reset(&mut self) {
        *self = LiveLoudness::new(self.rate);
    }
    /// Feed interleaved stereo frames.
    pub fn process(&mut self, stereo: &[f32]) {
        for fr in stereo.as_chunks::<2>().0 {
            for (c, &x) in fr.iter().enumerate() {
                let y = self.hp.tick(c, self.shelf.tick(c, x as f64));
                self.acc += y * y;
            }
            self.n += 1;
            if self.n == self.block {
                self.blocks[self.idx] = self.acc / self.block as f64;
                self.idx = (self.idx + 1) % BLOCKS;
                self.filled = (self.filled + 1).min(BLOCKS);
                self.acc = 0.0;
                self.n = 0;
            }
        }
    }
    fn mean_of_last(&self, k: usize) -> Option<f64> {
        if self.filled < k {
            return None;
        }
        let sum: f64 = (1..=k).map(|i| self.blocks[(self.idx + BLOCKS - i) % BLOCKS]).sum();
        let ms = sum / k as f64;
        (ms > 1e-15).then(|| -0.691 + 10.0 * ms.log10())
    }
    /// Momentary loudness (last 400 ms), LUFS. None until 400 ms have played, or in silence.
    pub fn momentary(&self) -> Option<f64> {
        self.mean_of_last(4)
    }
    /// Short-term loudness (last 3 s), LUFS. None until 3 s have played, or in silence.
    pub fn short_term(&self) -> Option<f64> {
        self.mean_of_last(BLOCKS)
    }
}
