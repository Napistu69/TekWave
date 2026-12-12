//! A streaming linear resampler for the live path only (when the sound card cannot run at the
//! project rate). Imports are resampled offline with rubato in tekwave-io at full quality.
//! Positions are tracked with whole numbers, so it never drifts, however long it runs.

/// Turns a stereo stream at rate_in into one at rate_out, without allocating.
#[derive(Clone, Debug)]
pub struct LinearResampler {
    rate_in: u64,
    rate_out: u64,
    /// Position between a and b, in units of 1/rate_out of an input frame.
    acc: u64,
    a: [f32; 2],
    b: [f32; 2],
}

impl LinearResampler {
    pub fn new(rate_in: u32, rate_out: u32) -> LinearResampler {
        LinearResampler { rate_in: rate_in.max(1) as u64, rate_out: rate_out.max(1) as u64, acc: 0, a: [0.0; 2], b: [0.0; 2] }
    }

    pub fn is_passthrough(&self) -> bool {
        self.rate_in == self.rate_out
    }

    /// Exactly how many input frames the next process call for out_frames will consume.
    pub fn input_needed(&self, out_frames: usize) -> usize {
        ((self.acc + self.rate_in * out_frames as u64) / self.rate_out) as usize
    }

    /// Fill out (stereo interleaved) from input (stereo interleaved, input_needed(out) frames).
    pub fn process(&mut self, input: &[f32], out: &mut [f32]) {
        let mut it = input.as_chunks::<2>().0.iter();
        for o in out.as_chunks_mut::<2>().0 {
            let t = self.acc as f32 / self.rate_out as f32;
            o[0] = self.a[0] + (self.b[0] - self.a[0]) * t;
            o[1] = self.a[1] + (self.b[1] - self.a[1]) * t;
            self.acc += self.rate_in;
            while self.acc >= self.rate_out {
                self.a = self.b;
                if let Some(f) = it.next() {
                    self.b = [f[0], f[1]];
                }
                self.acc -= self.rate_out;
            }
        }
    }
}
