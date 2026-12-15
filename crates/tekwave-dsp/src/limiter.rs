//! True-peak brickwall limiter (clean-room, from the textbook look-ahead design):
//! 1. An 8x oversampled detector (our own windowed-sinc interpolator, 64 taps per phase, Kaiser
//!    window, with a parabola fitted at each local top) estimates the peak between samples,
//!    finer than the 4x ITU-R BS.1770 meter.
//! 2. Required gain r = min(1, ceiling / peak) for each sample (both neighbouring intervals).
//! 3. Sliding minimum of r over the look-ahead window W, then a one-pole release, then a moving
//!    average of length W, so the gain is already down when the peak arrives and never exceeds r.
//! 4. The audio is delayed by W + 31 samples (the detector needs 32 samples of future) and
//!    multiplied by that gain. Channels are linked, so the stereo image never shifts.
use std::f64::consts::PI;

use tekwave_core::fx::Limiter;

const OS: usize = 8; // detector oversampling
const HALF: usize = 32; // samples of future the detector needs
const TAPS: usize = 2 * HALF; // per phase

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > 1e-12 * sum {
        term *= (x / (2.0 * k)).powi(2);
        sum += term;
        k += 1.0;
    }
    sum
}

/// Interpolation taps for positions m + p/OS (p = 1 .. OS-1) from samples m-(HALF-1) ..= m+HALF.
/// Each phase is normalised to unity gain at DC.
pub fn interpolator() -> [[f64; TAPS]; OS - 1] {
    let beta = 8.0;
    let mut h = [[0.0; TAPS]; OS - 1];
    for p in 1..OS {
        let t = p as f64 / OS as f64;
        let mut sum = 0.0;
        for (k, v) in h[p - 1].iter_mut().enumerate() {
            let u = t - (k as f64 - (HALF - 1) as f64); // distance from sample m + (k - (HALF - 1))
            let sinc = if u.abs() < 1e-12 { 1.0 } else { (PI * u).sin() / (PI * u) };
            let r = u / HALF as f64;
            let win = if r.abs() >= 1.0 { 0.0 } else { bessel_i0(beta * (1.0 - r * r).sqrt()) / bessel_i0(beta) };
            *v = sinc * win;
            sum += *v;
        }
        for v in h[p - 1].iter_mut() {
            *v /= sum;
        }
    }
    h
}

#[derive(Clone, Debug)]
pub struct LimiterProc {
    pub bypass: bool,
    input_gain: f64,
    ceiling: f64,
    w: usize,
    release: f64,
    fir: [[f64; TAPS]; OS - 1],
    hist: [[f64; TAPS]; 2],
    q_prev: f64,
    // sliding minimum (monotonic deque in a ring)
    dq_val: Vec<f64>,
    dq_idx: Vec<u64>,
    dq_head: usize,
    dq_len: usize,
    n: u64,
    env: f64,
    boxbuf: Vec<f64>,
    box_pos: usize,
    box_sum: f64,
    delay: Vec<[f32; 2]>,
    d_pos: usize,
    /// Smallest gain applied since last read (for a gain-reduction meter).
    pub min_gain: f64,
}

impl LimiterProc {
    pub fn new(l: &Limiter, rate: u32) -> LimiterProc {
        let l = l.clamped();
        let w = ((l.lookahead_ms * rate as f64 / 1000.0).round() as usize).max(1);
        let lat = w + HALF - 1;
        LimiterProc {
            bypass: false,
            input_gain: 10f64.powf(l.input_gain_db / 20.0),
            ceiling: 10f64.powf(l.ceiling_dbtp / 20.0),
            w,
            release: 1.0 - (-1.0 / (l.release_ms / 1000.0 * rate as f64)).exp(),
            fir: interpolator(),
            hist: [[0.0; TAPS]; 2],
            q_prev: 0.0,
            dq_val: vec![0.0; w + 1],
            dq_idx: vec![0; w + 1],
            dq_head: 0,
            dq_len: 0,
            n: 0,
            env: 1.0,
            boxbuf: vec![1.0; w],
            box_pos: 0,
            box_sum: w as f64,
            delay: vec![[0.0; 2]; lat],
            d_pos: 0,
            min_gain: 1.0,
        }
    }

    /// Frames of delay (look-ahead plus the detector's).
    pub fn latency(&self) -> usize {
        self.delay.len()
    }

    pub fn reset(&mut self) {
        self.hist = [[0.0; TAPS]; 2];
        self.q_prev = 0.0;
        self.dq_head = 0;
        self.dq_len = 0;
        self.n = 0;
        self.env = 1.0;
        self.boxbuf.iter_mut().for_each(|v| *v = 1.0);
        self.box_pos = 0;
        self.box_sum = self.w as f64;
        self.delay.iter_mut().for_each(|v| *v = [0.0; 2]);
        self.d_pos = 0;
    }

    #[inline]
    fn push_min(&mut self, v: f64) -> f64 {
        let cap = self.dq_val.len();
        // Drop larger values from the back, then expired ones from the front.
        while self.dq_len > 0 {
            let back = (self.dq_head + self.dq_len - 1) % cap;
            if self.dq_val[back] >= v {
                self.dq_len -= 1;
            } else {
                break;
            }
        }
        let at = (self.dq_head + self.dq_len) % cap;
        self.dq_val[at] = v;
        self.dq_idx[at] = self.n;
        self.dq_len += 1;
        while self.dq_idx[self.dq_head] + (self.w as u64) <= self.n {
            self.dq_head = (self.dq_head + 1) % cap;
            self.dq_len -= 1;
        }
        self.dq_val[self.dq_head]
    }

    /// Process interleaved stereo in place.
    pub fn process(&mut self, buf: &mut [f32]) {
        for fr in buf.as_chunks_mut::<2>().0 {
            let x = [fr[0] as f64 * self.input_gain, fr[1] as f64 * self.input_gain];
            // Detector on the gained input.
            let mut q: f64 = 0.0;
            for (c, xc) in x.iter().enumerate() {
                let h = &mut self.hist[c];
                h.copy_within(1.., 0);
                h[TAPS - 1] = *xc;
                // h[HALF - 1] is sample m, h[HALF] is m + 1; v holds the OS + 1 points from m to m + 1.
                let mut v = [0.0; OS + 1];
                v[0] = h[HALF - 1].abs();
                v[OS] = h[HALF].abs();
                for (p, taps) in self.fir.iter().enumerate() {
                    v[p + 1] = taps.iter().zip(h.iter()).map(|(a, b)| a * b).sum::<f64>().abs();
                }
                q = q.max(v[0]).max(v[OS]);
                for j in 1..OS {
                    let (y1, y2, y3) = (v[j - 1], v[j], v[j + 1]);
                    if y2 >= y1 && y2 >= y3 {
                        // A parabola through the three points finds the top between grid points.
                        let d = y1 - 2.0 * y2 + y3;
                        let top = if d < 0.0 { y2 - (y1 - y3).powi(2) / (8.0 * d) } else { y2 };
                        q = q.max(top);
                    } else {
                        q = q.max(y2);
                    }
                }
            }
            let peak = q.max(self.q_prev);
            self.q_prev = q;
            let r = if peak > self.ceiling { self.ceiling / peak } else { 1.0 };
            let m = self.push_min(r);
            self.n += 1;
            self.env = m.min(self.env + (1.0 - self.env) * self.release);
            self.box_sum += self.env - self.boxbuf[self.box_pos];
            self.boxbuf[self.box_pos] = self.env;
            self.box_pos = (self.box_pos + 1) % self.w;
            let g = (self.box_sum / self.w as f64).min(1.0);
            let out = self.delay[self.d_pos];
            if self.bypass {
                self.delay[self.d_pos] = [fr[0], fr[1]];
                fr[0] = out[0];
                fr[1] = out[1];
            } else {
                self.delay[self.d_pos] = [x[0] as f32, x[1] as f32];
                self.min_gain = self.min_gain.min(g);
                fr[0] = (out[0] as f64 * g) as f32;
                fr[1] = (out[1] as f64 * g) as f32;
            }
            self.d_pos = (self.d_pos + 1) % self.delay.len();
        }
    }
}
