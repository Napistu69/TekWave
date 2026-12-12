//! The mixer: one render function for live playback and for export, so what you hear is what
//! you get. Everything it needs is allocated when the graph is built; render() never allocates,
//! locks or touches the disk, so it is safe inside the audio callback.
use std::collections::HashMap;
use std::sync::Arc;

use tekwave_core::audio::{db_to_gain, AudioBuffer};
use tekwave_core::project::{Curve, Edge, Project, MASTER};

use crate::eq::Eq3Filter;
use crate::fade::clip_fade_gain;

/// Largest block rendered in one pass; bigger requests are split.
pub const MAX_BLOCK: usize = 4096;

#[derive(Clone, Debug)]
pub struct MixClip {
    pub data: Arc<AudioBuffer>,
    pub pos: u64,
    pub src_start: u64,
    pub len: u64,
    pub gain: f32,
    pub fade_in: Option<(u64, Curve)>,
    pub fade_out: Option<(u64, Curve)>,
}

impl MixClip {
    pub fn end(&self) -> u64 {
        self.pos + self.len
    }
}

#[derive(Clone, Debug)]
pub struct MixTrack {
    pub id: String,
    pub gain: f32,
    /// Constant-power pan gains (left, right): unity at centre, total power constant.
    pub pan_gains: (f32, f32),
    pub audible: bool,
    pub clips: Vec<MixClip>,
    pub eq: Option<Eq3Filter>,
    /// Highest level since the meters were last read (left, right).
    pub peak: [f32; 2],
}

/// Constant-power pan law, normalised so a centred track plays at its own level:
/// left = sqrt(2) cos(theta), right = sqrt(2) sin(theta), theta = (pan + 1) pi / 4.
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let theta = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    (std::f32::consts::SQRT_2 * theta.cos(), std::f32::consts::SQRT_2 * theta.sin())
}

/// Meter readings for one rendered block.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BlockMeter {
    pub peak: [f32; 2],
    pub sum_sq: [f64; 2],
    pub frames: usize,
    /// Samples at or above full scale (0 dBFS) in this block.
    pub clipped: u32,
}

impl BlockMeter {
    pub fn rms(&self, ch: usize) -> f32 {
        if self.frames == 0 { 0.0 } else { (self.sum_sq[ch] / self.frames as f64).sqrt() as f32 }
    }
    pub fn merge(&mut self, o: &BlockMeter) {
        for c in 0..2 {
            self.peak[c] = self.peak[c].max(o.peak[c]);
            self.sum_sq[c] += o.sum_sq[c];
        }
        self.frames += o.frames;
        self.clipped += o.clipped;
    }
}

#[derive(Clone, Debug)]
pub struct MixGraph {
    pub rate: u32,
    pub tracks: Vec<MixTrack>,
    pub master_gain: f32,
    pub master_eq: Option<Eq3Filter>,
    /// End of the last clip, in samples.
    pub length: u64,
    scratch: Vec<f32>,
}

impl MixGraph {
    pub fn empty(rate: u32) -> MixGraph {
        MixGraph { rate, tracks: Vec::new(), master_gain: 1.0, master_eq: None, length: 0, scratch: vec![0.0; MAX_BLOCK * 2] }
    }

    /// Build from a project and its decoded audio (asset id -> audio at the project rate).
    /// Clips whose audio is missing or at another rate are left out and named in the second value.
    pub fn build(p: &Project, assets: &HashMap<String, Arc<AudioBuffer>>) -> (MixGraph, Vec<String>) {
        let mut g = MixGraph::empty(p.sample_rate);
        let mut problems = Vec::new();
        for t in &p.tracks {
            let mut clips = Vec::new();
            for c in p.clips.iter().filter(|c| c.track == t.id) {
                let Some(data) = assets.get(&c.asset) else {
                    problems.push(format!("clip {} (audio {} not loaded)", c.id, c.asset));
                    continue;
                };
                if data.rate != p.sample_rate || (c.src_start + c.len) as usize > data.frames() {
                    problems.push(format!("clip {} (audio does not match the project)", c.id));
                    continue;
                }
                clips.push(MixClip {
                    data: data.clone(),
                    pos: c.pos,
                    src_start: c.src_start,
                    len: c.len,
                    gain: db_to_gain(c.gain_db),
                    fade_in: p.fade(&c.id, Edge::In).map(|f| (f.len, f.curve)),
                    fade_out: p.fade(&c.id, Edge::Out).map(|f| (f.len, f.curve)),
                });
            }
            clips.sort_by_key(|c| c.pos);
            g.length = g.length.max(clips.iter().map(|c| c.end()).max().unwrap_or(0));
            let eq = p.effect_for(&t.id).filter(|e| e.enabled && !e.params.is_flat()).map(|e| Eq3Filter::new(p.sample_rate, e.params));
            g.tracks.push(MixTrack { id: t.id.clone(), gain: db_to_gain(t.gain_db), pan_gains: pan_gains(t.pan), audible: p.audible(t), clips, eq, peak: [0.0; 2] });
        }
        g.master_gain = db_to_gain(p.master.gain_db);
        g.master_eq = p.effect_for(MASTER).filter(|e| e.enabled && !e.params.is_flat()).map(|e| Eq3Filter::new(p.sample_rate, e.params));
        (g, problems)
    }

    /// Render stereo interleaved audio starting at timeline frame start into out.
    pub fn render(&mut self, start: u64, out: &mut [f32]) -> BlockMeter {
        let mut meter = BlockMeter::default();
        let mut done = 0usize;
        let total = out.len() / 2;
        while done < total {
            let n = (total - done).min(MAX_BLOCK);
            let m = self.render_block(start + done as u64, &mut out[done * 2..(done + n) * 2]);
            meter.merge(&m);
            done += n;
        }
        meter
    }

    fn render_block(&mut self, start: u64, out: &mut [f32]) -> BlockMeter {
        let n = out.len() / 2;
        out.fill(0.0);
        let end = start + n as u64;
        let scratch = &mut self.scratch[..n * 2];
        for t in self.tracks.iter_mut() {
            if !t.audible {
                continue;
            }
            scratch.fill(0.0);
            let mut any = false;
            for c in &t.clips {
                if c.pos >= end {
                    break;
                }
                if c.end() <= start {
                    continue;
                }
                any = true;
                let from = c.pos.max(start);
                let to = c.end().min(end);
                let ch = c.data.channels as usize;
                let src = &c.data.samples;
                for f in from..to {
                    let i = f - c.pos;
                    let g = c.gain * clip_fade_gain(i, c.len, c.fade_in, c.fade_out);
                    let s = (c.src_start + i) as usize * ch;
                    let (l, r) = if ch == 1 { (src[s], src[s]) } else { (src[s], src[s + 1]) };
                    let o = (f - start) as usize * 2;
                    scratch[o] += l * g;
                    scratch[o + 1] += r * g;
                }
            }
            // An EQ keeps ringing after a clip ends, so it runs whenever it has state.
            if let Some(eq) = t.eq.as_mut() {
                for fr in scratch.as_chunks_mut::<2>().0 {
                    fr[0] = eq.process(0, fr[0]);
                    fr[1] = eq.process(1, fr[1]);
                }
            } else if !any {
                continue;
            }
            let (gl, gr) = (t.gain * t.pan_gains.0, t.gain * t.pan_gains.1);
            for (o, s) in out.as_chunks_mut::<2>().0.iter_mut().zip(scratch.as_chunks::<2>().0) {
                let (l, r) = (s[0] * gl, s[1] * gr);
                t.peak[0] = t.peak[0].max(l.abs());
                t.peak[1] = t.peak[1].max(r.abs());
                o[0] += l;
                o[1] += r;
            }
        }
        let mut m = BlockMeter { frames: n, ..Default::default() };
        for fr in out.as_chunks_mut::<2>().0 {
            for c in 0..2 {
                let mut v = fr[c];
                if let Some(eq) = self.master_eq.as_mut() {
                    v = eq.process(c, v);
                }
                v *= self.master_gain;
                fr[c] = v;
                let a = v.abs();
                m.peak[c] = m.peak[c].max(a);
                m.sum_sq[c] += (v as f64) * (v as f64);
                if a >= 1.0 {
                    m.clipped += 1;
                }
            }
        }
        m
    }

    /// Read and reset each track's peak meter.
    pub fn take_track_peaks(&mut self) -> Vec<(String, [f32; 2])> {
        self.tracks.iter_mut().map(|t| (t.id.clone(), std::mem::take(&mut t.peak))).collect()
    }

    /// Clear filter memory (after a seek, so the old position's tail does not leak in).
    pub fn reset_state(&mut self) {
        for t in self.tracks.iter_mut() {
            if let Some(eq) = t.eq.as_mut() {
                eq.reset();
            }
        }
        if let Some(eq) = self.master_eq.as_mut() {
            eq.reset();
        }
    }
}

/// Render frames [start, end) of the mix offline (export, CLI). Same code as playback.
pub fn render_range(graph: &mut MixGraph, start: u64, end: u64) -> (AudioBuffer, BlockMeter) {
    graph.reset_state();
    let frames = end.saturating_sub(start) as usize;
    let mut out = vec![0.0f32; frames * 2];
    let m = graph.render(start, &mut out);
    (AudioBuffer::new(graph.rate, 2, out), m)
}
