//! Noise gate / downward expander and compressor. Both link the two channels (the louder one
//! drives the gain), delay the audio by their look-ahead, never allocate after new(), and record
//! the smallest gain they applied in min_gain for a gain-reduction meter.
use tekwave_core::fx::{Compressor, Gate};

use crate::filters::{pass2, Section};

fn coef(ms: f64, rate: f64) -> f64 {
    (-1.0 / (ms / 1000.0 * rate)).exp()
}
fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

/// A fixed-length stereo delay line (length 0 passes audio straight through).
#[derive(Clone, Debug)]
struct Delay {
    buf: Vec<[f32; 2]>,
    pos: usize,
}
impl Delay {
    fn new(n: usize) -> Delay {
        Delay { buf: vec![[0.0; 2]; n], pos: 0 }
    }
    #[inline]
    fn push(&mut self, x: [f32; 2]) -> [f32; 2] {
        if self.buf.is_empty() {
            return x;
        }
        let out = std::mem::replace(&mut self.buf[self.pos], x);
        self.pos = (self.pos + 1) % self.buf.len();
        out
    }
    fn reset(&mut self) {
        self.buf.iter_mut().for_each(|v| *v = [0.0; 2]);
        self.pos = 0;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateState {
    Closed,
    Open,
    Hold,
}

#[derive(Clone, Debug)]
pub struct GateProc {
    pub bypass: bool,
    p: Gate,
    att: f64,
    rel: f64,
    hold: usize,
    hold_left: usize,
    pub state: GateState,
    gain: f64,
    floor: f64,
    delay: Delay,
    pub min_gain: f64,
}

impl GateProc {
    pub fn new(g: &Gate, rate: u32) -> GateProc {
        let p = g.clamped();
        let r = rate as f64;
        GateProc {
            bypass: false,
            att: coef(p.attack_ms, r),
            rel: coef(p.release_ms, r),
            hold: (p.hold_ms / 1000.0 * r).round() as usize,
            hold_left: 0,
            state: GateState::Open,
            gain: 1.0,
            floor: 10f64.powf(p.range_db / 20.0),
            delay: Delay::new((p.lookahead_ms / 1000.0 * r).round() as usize),
            min_gain: 1.0,
            p,
        }
    }
    pub fn latency(&self) -> usize {
        self.delay.buf.len()
    }
    pub fn reset(&mut self) {
        self.state = GateState::Open;
        self.gain = 1.0;
        self.hold_left = 0;
        self.delay.reset();
    }
    /// Target gain for the current state and level.
    fn target(&self, level_db: f64) -> f64 {
        match self.state {
            GateState::Open | GateState::Hold => 1.0,
            GateState::Closed if self.p.ratio > 0.0 => {
                // Expander: below the threshold every dB down becomes ratio dB down.
                let below = (level_db - self.p.threshold_db).min(0.0);
                10f64.powf((below * (self.p.ratio - 1.0)).max(self.p.range_db) / 20.0)
            }
            GateState::Closed => self.floor,
        }
    }
    pub fn process(&mut self, buf: &mut [f32]) {
        for fr in buf.as_chunks_mut::<2>().0 {
            let level = db((fr[0].abs().max(fr[1].abs())) as f64);
            self.state = match self.state {
                _ if level > self.p.threshold_db => {
                    self.hold_left = self.hold;
                    GateState::Open
                }
                GateState::Open | GateState::Hold if level > self.p.close_db => {
                    self.hold_left = self.hold;
                    GateState::Open
                }
                GateState::Open | GateState::Hold if self.hold_left > 0 => {
                    self.hold_left -= 1;
                    GateState::Hold
                }
                _ => GateState::Closed,
            };
            let t = self.target(level);
            let a = if t > self.gain { self.att } else { self.rel };
            self.gain = t + (self.gain - t) * a;
            if (self.gain - t).abs() < 1e-9 {
                self.gain = t;
            }
            let out = self.delay.push(*fr);
            if self.bypass {
                *fr = out;
            } else {
                self.min_gain = self.min_gain.min(self.gain);
                fr[0] = (out[0] as f64 * self.gain) as f32;
                fr[1] = (out[1] as f64 * self.gain) as f32;
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct CompressorProc {
    pub bypass: bool,
    p: Compressor,
    att: f64,
    rel: f64,
    rms_a: f64,
    ms: f64,
    yl: f64,
    makeup: f64,
    delay: Delay,
    hpf: Option<Section>,
    /// Which of the mixer's key buffers drives the detector (set by MixGraph::build).
    pub key: Option<usize>,
    pub min_gain: f64,
}

impl CompressorProc {
    pub fn new(c: &Compressor, rate: u32) -> CompressorProc {
        let p = c.clamped();
        let r = rate as f64;
        CompressorProc {
            bypass: false,
            att: coef(p.attack_ms, r),
            rel: coef(p.release_ms, r),
            rms_a: if p.rms_ms > 0.0 { coef(p.rms_ms, r) } else { 0.0 },
            ms: 0.0,
            yl: 0.0,
            makeup: p.makeup(),
            delay: Delay::new((p.lookahead_ms / 1000.0 * r).round() as usize),
            hpf: (p.sc_hpf_hz > 0.0).then(|| Section::new(pass2(true, r, p.sc_hpf_hz, std::f64::consts::FRAC_1_SQRT_2))),
            key: None,
            min_gain: 1.0,
            p,
        }
    }
    pub fn latency(&self) -> usize {
        self.delay.buf.len()
    }
    pub fn reset(&mut self) {
        self.ms = 0.0;
        self.yl = 0.0;
        self.delay.reset();
        if let Some(h) = &mut self.hpf {
            h.reset();
        }
    }
    /// The track id of the external sidechain, if any.
    pub fn sidechain(&self) -> Option<&str> {
        self.p.sidechain.as_deref()
    }
    /// Gain reduction (dB, 0 or more) the detector holds right now.
    pub fn reduction_db(&self) -> f64 {
        self.yl
    }
    pub fn process(&mut self, buf: &mut [f32]) {
        self.process_keyed(buf, None);
    }
    /// Compress buf; the detector listens to key (interleaved stereo, at least buf's length)
    /// when given, otherwise to buf itself. Either way through the sidechain filter if set.
    pub fn process_keyed(&mut self, buf: &mut [f32], key: Option<&[f32]>) {
        let identity = self.p.ratio == 1.0 && self.makeup == 0.0;
        for (i, fr) in buf.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let (mut l, mut r) = match key {
                Some(k) => (k[2 * i] as f64, k[2 * i + 1] as f64),
                None => (fr[0] as f64, fr[1] as f64),
            };
            if let Some(h) = &mut self.hpf {
                l = h.tick(0, l);
                r = h.tick(1, r);
            }
            let peak = l.abs().max(r.abs());
            let level = if self.rms_a > 0.0 {
                self.ms = self.rms_a * self.ms + (1.0 - self.rms_a) * peak * peak;
                db(self.ms.sqrt())
            } else {
                db(peak)
            };
            let xl = level - self.p.static_db(level);
            // Smooth branching peak detector (Giannoulis et al. 2012): attack while the needed
            // reduction rises, release while it falls, each with its own exact time constant.
            let a = if xl > self.yl { self.att } else { self.rel };
            self.yl = a * self.yl + (1.0 - a) * xl;
            if self.yl < 1e-12 {
                self.yl = 0.0;
            }
            let out = self.delay.push(*fr);
            if self.bypass || identity {
                *fr = out;
                continue;
            }
            let g = 10f64.powf((self.makeup - self.yl) / 20.0);
            self.min_gain = self.min_gain.min(10f64.powf(-self.yl / 20.0));
            let m = self.p.mix;
            for c in 0..2 {
                let x = out[c] as f64;
                fr[c] = (x * (m * g + (1.0 - m))) as f32;
            }
        }
    }
}
