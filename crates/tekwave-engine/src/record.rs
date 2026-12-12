//! Recording: the input callback pushes samples into a lock-free ring; a writer thread streams
//! them to recordings/take-*.wav and updates the WAV header every second, so a crash costs at
//! most about a second of audio. On stop the file is finished; on the next start any take left
//! behind is found and repaired (tekwave-io wavfix).
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use crate::shared::{raise, Shared};

/// The input callback's core. Real-time safe.
pub struct InputCore {
    tx: rtrb::Producer<f32>,
    shared: Arc<Shared>,
    take_channels: usize,
}

impl InputCore {
    pub fn new(tx: rtrb::Producer<f32>, shared: Arc<Shared>, take_channels: usize) -> InputCore {
        InputCore { tx, shared, take_channels: take_channels.clamp(1, 2) }
    }

    /// Take the first one or two channels of an interleaved device buffer.
    pub fn push(&mut self, data: &[f32], device_channels: usize) {
        let dc = device_channels.max(1);
        let tc = self.take_channels.min(dc);
        let sh = &*self.shared;
        let mut peak = [0.0f32; 2];
        for f in data.chunks_exact(dc) {
            for c in 0..tc {
                peak[c] = peak[c].max(f[c].abs());
            }
        }
        if tc == 1 {
            peak[1] = peak[0];
        }
        raise(&sh.in_peak[0], peak[0]);
        raise(&sh.in_peak[1], peak[1]);
        if peak[0] >= 1.0 || peak[1] >= 1.0 {
            sh.in_clips.fetch_add(1, Ordering::Relaxed);
        }
        if !sh.recording.load(Ordering::Relaxed) {
            return;
        }
        let frames = data.len() / dc;
        if self.tx.slots() < frames * tc {
            sh.rec_dropped.fetch_add(frames as u64, Ordering::Relaxed);
            return;
        }
        // Single producer: free space only grows between the check above and these pushes.
        for f in data.chunks_exact(dc) {
            for &v in &f[..tc] {
                let _ = self.tx.push(v);
            }
        }
        sh.rec_frames.fetch_add(frames as u64, Ordering::Relaxed);
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FinishedTake {
    pub path: PathBuf,
    pub frames: u64,
    pub rate: u32,
    pub channels: u16,
    /// Where on the timeline the take starts.
    pub start_pos: u64,
}

/// The disk side of a recording.
pub struct TakeWriter {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<Result<u64, String>>>,
    pub path: PathBuf,
    pub rate: u32,
    pub channels: u16,
    pub start_pos: u64,
}

/// Ring size: two seconds of audio.
pub fn ring(rate: u32, channels: u16) -> (rtrb::Producer<f32>, rtrb::Consumer<f32>) {
    rtrb::RingBuffer::new(rate as usize * channels as usize * 2)
}

/// A fresh take file name in recordings/ (never overwrites an existing take).
pub fn new_take_path(project_dir: &Path) -> std::io::Result<PathBuf> {
    let dir = project_dir.join(tekwave_core::store::RECORDINGS_DIR);
    std::fs::create_dir_all(&dir)?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let mut n = 0;
    loop {
        let p = dir.join(if n == 0 { format!("take-{stamp}.wav") } else { format!("take-{stamp}-{n}.wav") });
        if !p.exists() {
            return Ok(p);
        }
        n += 1;
    }
}

impl TakeWriter {
    pub fn start(path: PathBuf, mut rx: rtrb::Consumer<f32>, rate: u32, channels: u16, start_pos: u64) -> Result<TakeWriter, String> {
        let spec = hound::WavSpec { channels, sample_rate: rate, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
        let mut w = hound::WavWriter::create(&path, spec).map_err(|e| format!("Could not create the recording file: {e}"))?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let flush_every = rate as u64 * channels as u64;
        let handle = std::thread::Builder::new()
            .name("tekwave-take-writer".into())
            .spawn(move || -> Result<u64, String> {
                let mut buf = vec![0.0f32; 16384];
                let mut since_flush = 0u64;
                let mut written = 0u64;
                loop {
                    let done = stop2.load(Ordering::Acquire);
                    // Whole frames only: the WAV header can only be updated on a frame boundary.
                    let ready = rx.slots().min(buf.len()) / channels as usize * channels as usize;
                    let a = rx.pop_partial_slice(&mut buf[..ready]).0.len();
                    for &s in &buf[..a] {
                        w.write_sample(s).map_err(|e| format!("Recording write failed: {e}"))?;
                    }
                    written += a as u64;
                    since_flush += a as u64;
                    if since_flush >= flush_every {
                        // Writes the samples so far and updates the header: the crash-safety point.
                        w.flush().map_err(|e| format!("Recording write failed: {e}"))?;
                        since_flush = 0;
                    }
                    if a == 0 {
                        if done && rx.is_empty() {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
                w.finalize().map_err(|e| format!("Could not finish the recording: {e}"))?;
                Ok(written / channels as u64)
            })
            .map_err(|e| format!("Could not start the recording thread: {e}"))?;
        Ok(TakeWriter { stop, handle: Some(handle), path, rate, channels, start_pos })
    }

    /// Finish writing everything still in the ring and close the file.
    pub fn finish(mut self) -> Result<FinishedTake, String> {
        self.stop.store(true, Ordering::Release);
        let frames = self.handle.take().ok_or("Recording already finished.")?.join().map_err(|_| "The recording thread crashed.".to_string())??;
        Ok(FinishedTake { path: self.path.clone(), frames, rate: self.rate, channels: self.channels, start_pos: self.start_pos })
    }
}

impl Drop for TakeWriter {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
