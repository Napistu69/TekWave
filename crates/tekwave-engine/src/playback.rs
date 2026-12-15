//! The output callback's core.
use std::sync::atomic::Ordering;
use std::sync::Arc;

use tekwave_dsp::live_loudness::LiveLoudness;
use tekwave_dsp::mixer::MixGraph;
use tekwave_dsp::resample::LinearResampler;

use crate::shared::{raise, Shared};

/// Device frames handled per inner pass.
const CHUNK: usize = 1024;
/// Project frames the render buffer can hold (CHUNK at up to an 8x rate ratio).
const RENDER_FRAMES: usize = CHUNK * 8 + 8;

pub type GraphTx = rtrb::Producer<Box<MixGraph>>;
pub type GraphRx = rtrb::Consumer<Box<MixGraph>>;

/// Queues between the control side and the callback: new graphs in, old graphs back out.
/// Graphs going to the callback, and retired graphs coming back to be freed off the audio thread.
pub type RetiredRx = rtrb::Consumer<Box<MixGraph>>;
pub type RetiredTx = rtrb::Producer<Box<MixGraph>>;

pub fn graph_queues() -> ((GraphTx, RetiredRx), (RetiredTx, GraphRx)) {
    let (new_tx, new_rx) = rtrb::RingBuffer::new(16);
    let (old_tx, old_rx) = rtrb::RingBuffer::new(64);
    ((new_tx, old_rx), (old_tx, new_rx))
}

pub struct PlaybackCore {
    graph: Box<MixGraph>,
    incoming: GraphRx,
    retired: rtrb::Producer<Box<MixGraph>>,
    shared: Arc<Shared>,
    resampler: LinearResampler,
    render: Vec<f32>,
    stereo: Vec<f32>,
    /// Momentary / short-term LUFS of what the project plays (before any sound-card resampling).
    loud: LiveLoudness,
}

impl PlaybackCore {
    /// project_rate is the mix's rate, device_rate the sound card's.
    pub fn new(shared: Arc<Shared>, incoming: GraphRx, retired: rtrb::Producer<Box<MixGraph>>, project_rate: u32, device_rate: u32) -> PlaybackCore {
        PlaybackCore {
            graph: Box::new(MixGraph::empty(project_rate)),
            incoming,
            retired,
            shared,
            resampler: LinearResampler::new(project_rate, device_rate),
            render: vec![0.0; RENDER_FRAMES * 2],
            stereo: vec![0.0; CHUNK * 2],
            loud: LiveLoudness::new(project_rate),
        }
    }

    /// Fill one device buffer (interleaved, device_channels wide). Real-time safe.
    pub fn fill(&mut self, out: &mut [f32], device_channels: usize) {
        let shared = self.shared.clone();
        let sh = &*shared;
        sh.callbacks.fetch_add(1, Ordering::Relaxed);
        while let Ok(g) = self.incoming.pop() {
            let old = std::mem::replace(&mut self.graph, g);
            // If the return queue is full the old graph is kept alive here instead of being freed
            // on this thread; the control side drains the queue every time it sends a graph.
            if let Err(rtrb::PushError::Full(old)) = self.retired.push(old) {
                std::mem::forget(old);
            }
        }
        if sh.seek_pending.swap(false, Ordering::Acquire) {
            let to = sh.seek_to.load(Ordering::Relaxed);
            sh.position.store(to, Ordering::Relaxed);
            self.graph.reset_state();
            self.graph.prime(to);
            self.loud.reset();
        }
        let ch = device_channels.max(1);
        if !sh.playing.load(Ordering::Relaxed) {
            out.fill(0.0);
            sh.out_rms[0].store(0, Ordering::Relaxed);
            sh.out_rms[1].store(0, Ordering::Relaxed);
            sh.set_lufs(None, None);
            if self.loud.rate() != 0 {
                self.loud.reset();
            }
            return;
        }
        let total = out.len() / ch;
        let mut done = 0;
        let mut sum = [0.0f64; 2];
        while done < total {
            let n = (total - done).min(CHUNK);
            let need = if self.resampler.is_passthrough() { n } else { self.resampler.input_needed(n).min(RENDER_FRAMES) };
            self.render_project(need);
            let stereo = &mut self.stereo[..n * 2];
            if self.resampler.is_passthrough() {
                stereo.copy_from_slice(&self.render[..n * 2]);
            } else {
                self.resampler.process(&self.render[..need * 2], stereo);
            }
            for (i, fr) in stereo.as_chunks::<2>().0.iter().enumerate() {
                let o = &mut out[(done + i) * ch..(done + i + 1) * ch];
                if ch == 1 {
                    o[0] = 0.5 * (fr[0] + fr[1]);
                } else {
                    o[0] = fr[0];
                    o[1] = fr[1];
                    for x in &mut o[2..] {
                        *x = 0.0;
                    }
                }
                sum[0] += (fr[0] as f64) * (fr[0] as f64);
                sum[1] += (fr[1] as f64) * (fr[1] as f64);
            }
            done += n;
        }
        for c in 0..2 {
            let rms = if total > 0 { (sum[c] / total as f64).sqrt() as f32 } else { 0.0 };
            sh.out_rms[c].store(rms.to_bits(), Ordering::Relaxed);
        }
    }

    /// Render n project frames into self.render, following the loop and the auto-stop point.
    fn render_project(&mut self, n: usize) {
        let shared = self.shared.clone();
        let sh = &*shared;
        let mut pos = sh.position.load(Ordering::Relaxed);
        let mut filled = 0usize;
        let loop_on = sh.loop_on.load(Ordering::Relaxed);
        let (ls, le) = (sh.loop_start.load(Ordering::Relaxed), sh.loop_end.load(Ordering::Relaxed));
        let looping = loop_on && le > ls;
        while filled < n {
            let mut take = n - filled;
            if looping {
                if pos >= le {
                    pos = ls;
                    self.graph.reset_state();
                    self.graph.prime(pos);
                }
                take = take.min((le - pos) as usize);
            }
            let m = self.graph.render(pos, &mut self.render[filled * 2..(filled + take) * 2]);
            if self.loud.rate() != self.graph.rate {
                self.loud = LiveLoudness::new(self.graph.rate);
            }
            self.loud.process(&self.render[filled * 2..(filled + take) * 2]);
            for (t, a) in self.graph.tracks.iter_mut().zip(&sh.gr_tracks) {
                raise(a, t.chain.take_reduction_db());
            }
            raise(&sh.gr_master, self.graph.master_chain.take_reduction_db());
            raise(&sh.out_peak[0], m.peak[0]);
            raise(&sh.out_peak[1], m.peak[1]);
            if m.clipped > 0 {
                sh.out_clips.fetch_add(m.clipped, Ordering::Relaxed);
            }
            pos += take as u64;
            filled += take;
        }
        sh.set_lufs(self.loud.momentary(), self.loud.short_term());
        sh.position.store(pos, Ordering::Relaxed);
        if !looping && !sh.recording.load(Ordering::Relaxed) && pos >= sh.stop_at.load(Ordering::Relaxed) {
            sh.playing.store(false, Ordering::Relaxed);
        }
    }
}
