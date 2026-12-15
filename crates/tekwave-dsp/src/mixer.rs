//! The mixer: one render function for live playback and for export, so what you hear is what
//! you get. Everything it needs is allocated when the graph is built; render() never allocates,
//! locks or touches the disk, so it is safe inside the audio callback.
use std::collections::HashMap;
use std::sync::Arc;

use tekwave_core::audio::{db_to_gain, AudioBuffer};
use tekwave_core::project::{Curve, Edge, Project};

use crate::chain::Chain;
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
    /// The track's insert chain (runs whenever it has state, even between clips).
    pub chain: Chain,
    /// Delay-compensation line so every track lines up with the slowest chain (pre-allocated).
    pdc: Vec<[f32; 2]>,
    pdc_pos: usize,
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
    /// Runs after master gain, so a limiter here is the last word on the level.
    pub master_chain: Chain,
    /// End of the last clip, in samples.
    pub length: u64,
    /// Total delay of the chains; clips are read this far ahead so output stays on the timeline.
    pub latency: usize,
    scratch: Vec<f32>,
    prime: Vec<f32>,
    /// Sidechain keys: the raw clip sound of each track a compressor listens to (track index),
    /// and a pre-allocated block buffer for each.
    key_tracks: Vec<usize>,
    keys: Vec<Vec<f32>>,
}

impl MixGraph {
    pub fn empty(rate: u32) -> MixGraph {
        MixGraph { rate, tracks: Vec::new(), master_gain: 1.0, master_chain: Chain::default(), length: 0, latency: 0, scratch: vec![0.0; MAX_BLOCK * 2], prime: vec![0.0; MAX_BLOCK * 2], key_tracks: Vec::new(), keys: Vec::new() }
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
            let (chain, skipped) = Chain::build(&t.inserts, p.sample_rate);
            problems.extend(skipped.into_iter().map(|s| format!("effect {s} on {} is not built in; passed through", t.name)));
            g.tracks.push(MixTrack { id: t.id.clone(), gain: db_to_gain(t.gain_db), pan_gains: pan_gains(t.pan), audible: p.audible(t), clips, chain, pdc: Vec::new(), pdc_pos: 0, peak: [0.0; 2] });
        }
        g.master_gain = db_to_gain(p.master.gain_db);
        let (mc, skipped) = Chain::build(&p.master.inserts, p.sample_rate);
        problems.extend(skipped.into_iter().map(|s| format!("effect {s} on the master is not built in; passed through")));
        g.master_chain = mc;
        // External sidechains: give each keyed track one buffer and point its compressors at it.
        let ids: Vec<String> = g.tracks.iter().map(|t| t.id.clone()).collect();
        let mut key_tracks: Vec<usize> = Vec::new();
        for chain in g.tracks.iter_mut().map(|t| &mut t.chain).chain(std::iter::once(&mut g.master_chain)) {
            for c in chain.compressors_mut() {
                let Some(name) = c.sidechain() else { continue };
                match ids.iter().position(|id| id == name) {
                    Some(ti) => {
                        let k = key_tracks.iter().position(|&x| x == ti).unwrap_or_else(|| {
                            key_tracks.push(ti);
                            key_tracks.len() - 1
                        });
                        c.key = Some(k);
                    }
                    None => problems.push(format!("a compressor's sidechain track {name} is gone; it listens to itself")),
                }
            }
        }
        g.keys = vec![vec![0.0; MAX_BLOCK * 2]; key_tracks.len()];
        g.key_tracks = key_tracks;
        // Delay compensation: pad every track up to the slowest track chain.
        let worst = g.tracks.iter().map(|t| t.chain.latency()).max().unwrap_or(0);
        for t in g.tracks.iter_mut() {
            t.pdc = vec![[0.0; 2]; worst - t.chain.latency()];
        }
        g.latency = worst + g.master_chain.latency();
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
        self.mix(start + self.latency as u64, out)
    }

    /// Feed the clips from timeline frame `start` through the chains into out.
    fn mix(&mut self, start: u64, out: &mut [f32]) -> BlockMeter {
        let n = out.len() / 2;
        out.fill(0.0);
        let scratch = &mut self.scratch[..n * 2];
        // Keys first (muted key tracks still drive their sidechains).
        for (k, &ti) in self.keys.iter_mut().zip(&self.key_tracks) {
            sum_clips(&self.tracks[ti].clips, start, &mut k[..n * 2]);
        }
        let keys = &self.keys;
        for t in self.tracks.iter_mut() {
            if !t.audible {
                continue;
            }
            let any = sum_clips(&t.clips, start, scratch);
            // A chain keeps ringing after a clip ends, so it runs whenever it exists.
            if !t.chain.is_empty() || !t.pdc.is_empty() {
                t.chain.process_keyed(scratch, keys);
                if !t.pdc.is_empty() {
                    for fr in scratch.as_chunks_mut::<2>().0 {
                        let old = t.pdc[t.pdc_pos];
                        t.pdc[t.pdc_pos] = [fr[0], fr[1]];
                        t.pdc_pos = (t.pdc_pos + 1) % t.pdc.len();
                        fr[0] = old[0];
                        fr[1] = old[1];
                    }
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
        if self.master_gain != 1.0 {
            out.iter_mut().for_each(|v| *v *= self.master_gain);
        }
        self.master_chain.process_keyed(out, &self.keys);
        let mut m = BlockMeter { frames: n, ..Default::default() };
        for fr in out.as_chunks_mut::<2>().0 {
            for c in 0..2 {
                let v = fr[c];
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
            t.chain.reset();
            t.pdc.iter_mut().for_each(|v| *v = [0.0; 2]);
            t.pdc_pos = 0;
        }
        self.master_chain.reset();
    }

    /// After a reset, run the `latency` frames before `start` through the chains so the first
    /// output frame is the audio at `start` (no silent gap, no lost transient). No allocation.
    pub fn prime(&mut self, start: u64) {
        let mut done = 0usize;
        let mut buf = std::mem::take(&mut self.prime);
        while done < self.latency {
            let k = (self.latency - done).min(MAX_BLOCK);
            self.mix(start + done as u64, &mut buf[..k * 2]);
            done += k;
        }
        self.prime = buf;
        for t in self.tracks.iter_mut() {
            t.peak = [0.0; 2];
        }
    }
}

/// Sum a track's clips (clip gain and fades applied) for timeline frames [start, start + out/2)
/// into out (cleared first). False when no clip touches the block.
fn sum_clips(clips: &[MixClip], start: u64, out: &mut [f32]) -> bool {
    out.fill(0.0);
    let end = start + (out.len() / 2) as u64;
    let mut any = false;
    for c in clips {
        if c.pos >= end {
            break;
        }
        if c.end() <= start {
            continue;
        }
        any = true;
        let ch = c.data.channels as usize;
        let src = &c.data.samples;
        for f in c.pos.max(start)..c.end().min(end) {
            let i = f - c.pos;
            let g = c.gain * clip_fade_gain(i, c.len, c.fade_in, c.fade_out);
            let s = (c.src_start + i) as usize * ch;
            let (l, r) = if ch == 1 { (src[s], src[s]) } else { (src[s], src[s + 1]) };
            let o = (f - start) as usize * 2;
            out[o] += l * g;
            out[o + 1] += r * g;
        }
    }
    any
}

/// Render frames [start, end) of the mix offline (export, CLI). Same code as playback.
pub fn render_range(graph: &mut MixGraph, start: u64, end: u64) -> (AudioBuffer, BlockMeter) {
    graph.reset_state();
    graph.prime(start);
    let frames = end.saturating_sub(start) as usize;
    let mut out = vec![0.0f32; frames * 2];
    let m = graph.render(start, &mut out);
    (AudioBuffer::new(graph.rate, 2, out), m)
}
