//! 3-band EQ from RBJ cookbook biquads, transposed direct form II, f64 state.
use tekwave_core::project::Eq3;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Coeffs {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

#[derive(Clone, Copy, Debug)]
pub enum Band {
    LowShelf,
    Peaking,
    HighShelf,
}

impl Coeffs {
    /// RBJ cookbook formulas. Shelves use slope S = 1.
    pub fn design(band: Band, rate: f64, freq: f64, gain_db: f64, q: f64) -> Coeffs {
        let a = 10f64.powf(gain_db / 40.0);
        let w0 = 2.0 * std::f64::consts::PI * (freq / rate).clamp(1e-5, 0.499);
        let (sw, cw) = (w0.sin(), w0.cos());
        let (b0, b1, b2, a0, a1, a2) = match band {
            Band::Peaking => {
                let alpha = sw / (2.0 * q.max(0.05));
                (1.0 + alpha * a, -2.0 * cw, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * cw, 1.0 - alpha / a)
            }
            Band::LowShelf | Band::HighShelf => {
                let s = 1.0f64;
                let alpha = sw / 2.0 * ((a + 1.0 / a) * (1.0 / s - 1.0) + 2.0).sqrt();
                let k = 2.0 * a.sqrt() * alpha;
                if matches!(band, Band::LowShelf) {
                    (
                        a * ((a + 1.0) - (a - 1.0) * cw + k),
                        2.0 * a * ((a - 1.0) - (a + 1.0) * cw),
                        a * ((a + 1.0) - (a - 1.0) * cw - k),
                        (a + 1.0) + (a - 1.0) * cw + k,
                        -2.0 * ((a - 1.0) + (a + 1.0) * cw),
                        (a + 1.0) + (a - 1.0) * cw - k,
                    )
                } else {
                    (
                        a * ((a + 1.0) + (a - 1.0) * cw + k),
                        -2.0 * a * ((a - 1.0) + (a + 1.0) * cw),
                        a * ((a + 1.0) + (a - 1.0) * cw - k),
                        (a + 1.0) - (a - 1.0) * cw + k,
                        2.0 * ((a - 1.0) - (a + 1.0) * cw),
                        (a + 1.0) - (a - 1.0) * cw - k,
                    )
                }
            }
        };
        Coeffs { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 }
    }

    /// Magnitude response in dB at freq (for tests and the EQ curve drawing).
    pub fn response_db(&self, rate: f64, freq: f64) -> f64 {
        let w = 2.0 * std::f64::consts::PI * freq / rate;
        let (c1, s1, c2, s2) = (w.cos(), w.sin(), (2.0 * w).cos(), (2.0 * w).sin());
        let nr = self.b0 + self.b1 * c1 + self.b2 * c2;
        let ni = -(self.b1 * s1 + self.b2 * s2);
        let dr = 1.0 + self.a1 * c1 + self.a2 * c2;
        let di = -(self.a1 * s1 + self.a2 * s2);
        10.0 * ((nr * nr + ni * ni) / (dr * dr + di * di)).log10()
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct State {
    z1: f64,
    z2: f64,
}

/// A 3-band EQ for up to 2 channels. All state is pre-allocated: safe in the audio callback.
#[derive(Clone, Debug)]
pub struct Eq3Filter {
    coeffs: [Coeffs; 3],
    state: [[State; 3]; 2],
    pub params: Eq3,
    pub bypass: bool,
}

impl Eq3Filter {
    pub fn new(rate: u32, params: Eq3) -> Eq3Filter {
        let p = params.clamped();
        let r = rate as f64;
        let coeffs = [
            Coeffs::design(Band::LowShelf, r, p.low_freq as f64, p.low_gain_db as f64, 0.707),
            Coeffs::design(Band::Peaking, r, p.mid_freq as f64, p.mid_gain_db as f64, p.mid_q as f64),
            Coeffs::design(Band::HighShelf, r, p.high_freq as f64, p.high_gain_db as f64, 0.707),
        ];
        Eq3Filter { coeffs, state: [[State::default(); 3]; 2], params: p, bypass: p.is_flat() }
    }

    pub fn response_db(&self, rate: u32, freq: f64) -> f64 {
        self.coeffs.iter().map(|c| c.response_db(rate as f64, freq)).sum()
    }

    pub fn reset(&mut self) {
        self.state = [[State::default(); 3]; 2];
    }

    #[inline]
    pub fn process(&mut self, ch: usize, x: f32) -> f32 {
        if self.bypass {
            return x;
        }
        let mut v = x as f64;
        let st = &mut self.state[ch.min(1)];
        for (c, s) in self.coeffs.iter().zip(st.iter_mut()) {
            let y = c.b0 * v + s.z1;
            s.z1 = c.b1 * v - c.a1 * y + s.z2;
            s.z2 = c.b2 * v - c.a2 * y;
            v = y;
        }
        // Flush denormals so a decaying tail never slows the CPU.
        for s in st.iter_mut() {
            if s.z1.abs() < 1e-25 {
                s.z1 = 0.0;
            }
            if s.z2.abs() < 1e-25 {
                s.z2 = 0.0;
            }
        }
        v as f32
    }

    /// Process an interleaved buffer in place (offline use).
    pub fn process_buffer(&mut self, samples: &mut [f32], channels: usize) {
        for frame in samples.chunks_exact_mut(channels) {
            for (ch, s) in frame.iter_mut().enumerate() {
                *s = self.process(ch, *s);
            }
        }
    }
}
