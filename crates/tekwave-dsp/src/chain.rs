//! The insert chain that runs on each track and on the master. Everything is allocated when the
//! chain is built; process() never allocates, locks or touches the disk.
use tekwave_core::fx::{Builtin, GraphicEq, Insert, ParamEq};

use crate::filters::{band_sections, peaking, Section};
use crate::dynamics::{CompressorProc, GateProc};
use crate::limiter::LimiterProc;

/// Biquad cascade with an output gain: the parametric and the graphic EQ.
#[derive(Clone, Debug)]
pub struct EqProc {
    pub sections: Vec<Section>,
    pub gain: f64,
}

impl EqProc {
    pub fn param(p: &ParamEq, rate: u32) -> EqProc {
        let p = p.clamped();
        let sections = p.bands.iter().flat_map(|b| band_sections(b, rate as f64)).map(Section::new).collect();
        EqProc { sections, gain: 10f64.powf(p.output_gain_db / 20.0) }
    }
    /// Graphic EQ: one peaking section per band, constant Q from the band width
    /// (Q = sqrt(2^N) / (2^N - 1): about 4.32 for a third of an octave, 1.41 for an octave).
    /// Bands centred above 0.45 x the sample rate are left out.
    pub fn graphic(g: &GraphicEq, rate: u32) -> EqProc {
        let g = g.clamped();
        let n = match g.mode {
            tekwave_core::fx::GraphicMode::ThirdOctave31 => 1.0 / 3.0,
            tekwave_core::fx::GraphicMode::Octave10 => 1.0,
        };
        let q = 2f64.powf(n).sqrt() / (2f64.powf(n) - 1.0);
        let r = rate as f64;
        let sections = g.mode.centres().into_iter().zip(&g.gains_db).filter(|(f, gain)| **gain != 0.0 && *f <= 0.45 * r).map(|(f, gain)| Section::new(peaking(r, f, *gain, q))).collect();
        EqProc { sections, gain: 10f64.powf(g.output_gain_db / 20.0) }
    }
    pub fn response_db(&self, rate: u32, freq: f64) -> f64 {
        self.sections.iter().map(|s| s.c.response_db(rate as f64, freq)).sum::<f64>() + 20.0 * self.gain.log10()
    }
    #[inline]
    pub fn process(&mut self, buf: &mut [f32]) {
        for fr in buf.as_chunks_mut::<2>().0 {
            for (ch, v) in fr.iter_mut().enumerate() {
                let mut x = *v as f64;
                for s in self.sections.iter_mut() {
                    x = s.tick(ch, x);
                }
                *v = (x * self.gain) as f32;
            }
        }
    }
    pub fn reset(&mut self) {
        self.sections.iter_mut().for_each(Section::reset);
    }
}

#[derive(Clone, Debug)]
pub enum Proc {
    Eq(EqProc),
    Limiter(Box<LimiterProc>),
    Gate(Box<GateProc>),
    Compressor(Box<CompressorProc>),
}

#[derive(Clone, Debug)]
pub struct Slot {
    pub id: String,
    pub bypass: bool,
    pub proc: Proc,
}

/// An ordered chain of processors working on interleaved stereo.
#[derive(Clone, Debug, Default)]
pub struct Chain {
    pub slots: Vec<Slot>,
}

impl Chain {
    /// Build from a track's or the master's inserts. Off inserts are left out; unknown kinds
    /// pass audio through (their names come back so the caller can tell the user).
    pub fn build(inserts: &[Insert], rate: u32) -> (Chain, Vec<String>) {
        let mut slots = Vec::new();
        let mut skipped = Vec::new();
        for i in inserts.iter().filter(|i| i.enabled) {
            let proc = match i.builtin() {
                Some(Builtin::ParamEq(p)) if !p.is_flat() => Proc::Eq(EqProc::param(&p, rate)),
                Some(Builtin::GraphicEq(g)) if !g.is_flat() => Proc::Eq(EqProc::graphic(&g, rate)),
                Some(Builtin::Limiter(l)) => Proc::Limiter(Box::new(LimiterProc::new(&l, rate))),
                Some(Builtin::Gate(g)) => Proc::Gate(Box::new(GateProc::new(&g, rate))),
                Some(Builtin::Compressor(c)) => Proc::Compressor(Box::new(CompressorProc::new(&c, rate))),
                Some(_) => continue, // a flat EQ does nothing
                None => {
                    skipped.push(format!("{} ({})", i.id, i.kind));
                    continue;
                }
            };
            let mut slot = Slot { id: i.id.clone(), bypass: i.bypass, proc };
            match &mut slot.proc {
                Proc::Limiter(l) => l.bypass = i.bypass,
                Proc::Gate(g) => g.bypass = i.bypass,
                Proc::Compressor(c) => c.bypass = i.bypass,
                Proc::Eq(_) => {}
            }
            slots.push(slot);
        }
        (Chain { slots }, skipped)
    }
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }
    /// Frames of delay the chain adds (reported for delay compensation).
    pub fn latency(&self) -> usize {
        self.slots.iter().map(|s| match &s.proc {
            Proc::Limiter(l) => l.latency(),
            Proc::Gate(g) => g.latency(),
            Proc::Compressor(c) => c.latency(),
            Proc::Eq(_) => 0,
        }).sum()
    }
    #[inline]
    pub fn process(&mut self, buf: &mut [f32]) {
        self.process_keyed(buf, &[]);
    }
    /// Like process, with the mixer's sidechain key buffers for compressors that use one.
    #[inline]
    pub fn process_keyed(&mut self, buf: &mut [f32], keys: &[Vec<f32>]) {
        for s in self.slots.iter_mut() {
            match &mut s.proc {
                Proc::Eq(e) => {
                    if !s.bypass {
                        e.process(buf)
                    }
                }
                // A bypassed limiter still delays, so timing never jumps.
                Proc::Limiter(l) => l.process(buf),
                Proc::Gate(g) => g.process(buf),
                Proc::Compressor(c) => {
                    let key = c.key.and_then(|k| keys.get(k)).map(|k| &k[..buf.len()]);
                    c.process_keyed(buf, key)
                }
            }
        }
    }
    /// Gain reduction (dB, 0 or more) the gates, compressors and limiters applied since the last
    /// call: the deepest one, read from their min_gain, which is then reset. No allocation.
    pub fn take_reduction_db(&mut self) -> f32 {
        let mut g = 1.0f64;
        for s in self.slots.iter_mut() {
            let m = match &mut s.proc {
                Proc::Limiter(l) => &mut l.min_gain,
                Proc::Gate(x) => &mut x.min_gain,
                Proc::Compressor(c) => &mut c.min_gain,
                Proc::Eq(_) => continue,
            };
            g = g.min(*m);
            *m = 1.0;
        }
        if g >= 1.0 { 0.0 } else { (-20.0 * g.max(1e-6).log10()) as f32 }
    }
    /// Every compressor in the chain (for wiring sidechain keys).
    pub fn compressors_mut(&mut self) -> impl Iterator<Item = &mut CompressorProc> {
        self.slots.iter_mut().filter_map(|s| match &mut s.proc {
            Proc::Compressor(c) => Some(c.as_mut()),
            _ => None,
        })
    }
    pub fn reset(&mut self) {
        for s in self.slots.iter_mut() {
            match &mut s.proc {
                Proc::Eq(e) => e.reset(),
                Proc::Limiter(l) => l.reset(),
                Proc::Gate(g) => g.reset(),
                Proc::Compressor(c) => c.reset(),
            }
        }
    }
}
