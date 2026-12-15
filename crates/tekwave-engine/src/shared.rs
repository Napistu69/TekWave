//! State shared between the window (control side) and the audio callbacks, all atomics.
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// Tracks that get a gain-reduction meter (std's Default covers arrays up to 32).
pub const MAX_GR_TRACKS: usize = 32;

#[derive(Default, Debug)]
pub struct Shared {
    pub playing: AtomicBool,
    pub recording: AtomicBool,
    /// Playhead, in samples at the project rate.
    pub position: AtomicU64,
    pub loop_on: AtomicBool,
    pub loop_start: AtomicU64,
    pub loop_end: AtomicU64,
    /// Stop by itself at the end of the project (off while recording).
    pub stop_at: AtomicU64,
    /// Seek requests from the window are applied by the callback (so filters reset in sync).
    pub seek_to: AtomicU64,
    pub seek_pending: AtomicBool,
    // Meters: f32 bits. Peaks hold the highest value since the window last read them.
    pub out_peak: [AtomicU32; 2],
    pub out_rms: [AtomicU32; 2],
    pub out_clips: AtomicU32,
    /// Momentary and short-term LUFS (f32 bits; NaN = no reading yet).
    pub lufs_m: AtomicU32,
    pub lufs_s: AtomicU32,
    /// Deepest gain reduction (dB, f32 bits) of each track's effects (graph order, first
    /// MAX_GR_TRACKS tracks) and of the master's, since the window last read them.
    pub gr_tracks: [AtomicU32; MAX_GR_TRACKS],
    pub gr_master: AtomicU32,
    pub in_peak: [AtomicU32; 2],
    pub in_clips: AtomicU32,
    /// Recorded frames so far, and frames lost because the disk could not keep up.
    pub rec_frames: AtomicU64,
    pub rec_dropped: AtomicU64,
    /// Callbacks that found no audio ready (should stay 0).
    pub underruns: AtomicU64,
    pub callbacks: AtomicU64,
}

/// Raise an atomic f32 (non-negative) to at least v. Non-negative floats order like their bits.
#[inline]
pub fn raise(a: &AtomicU32, v: f32) {
    let v = if v.is_finite() { v.max(0.0) } else { 0.0 };
    a.fetch_max(v.to_bits(), Ordering::Relaxed);
}

#[inline]
pub fn load_f32(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Relaxed))
}

#[derive(serde::Serialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Meters {
    pub out_peak: [f32; 2],
    pub out_rms: [f32; 2],
    pub out_clipped: bool,
    /// Momentary (400 ms) and short-term (3 s) loudness of the playing mix, LUFS.
    pub lufs_momentary: Option<f32>,
    pub lufs_short: Option<f32>,
    /// Gain reduction in dB per track (graph order) and on the master.
    pub gr_tracks: [f32; MAX_GR_TRACKS],
    pub gr_master: f32,
    pub in_peak: [f32; 2],
    pub in_clipped: bool,
}

impl Shared {
    pub fn new() -> Shared {
        let s = Shared::default();
        s.set_lufs(None, None);
        s.stop_at.store(u64::MAX, Ordering::Relaxed);
        s
    }

    /// Read the meters and reset the peak holds (the window polls this about 30 times a second).
    pub fn take_meters(&self) -> Meters {
        let take = |a: &AtomicU32| f32::from_bits(a.swap(0, Ordering::Relaxed));
        Meters {
            out_peak: [take(&self.out_peak[0]), take(&self.out_peak[1])],
            out_rms: [load_f32(&self.out_rms[0]), load_f32(&self.out_rms[1])],
            out_clipped: self.out_clips.swap(0, Ordering::Relaxed) > 0,
            lufs_momentary: Some(load_f32(&self.lufs_m)).filter(|v| v.is_finite()),
            lufs_short: Some(load_f32(&self.lufs_s)).filter(|v| v.is_finite()),
            gr_tracks: std::array::from_fn(|i| take(&self.gr_tracks[i])),
            gr_master: take(&self.gr_master),
            in_peak: [take(&self.in_peak[0]), take(&self.in_peak[1])],
            in_clipped: self.in_clips.swap(0, Ordering::Relaxed) > 0,
        }
    }

    #[inline]
    pub fn set_lufs(&self, momentary: Option<f64>, short: Option<f64>) {
        let bits = |v: Option<f64>| v.map(|x| x as f32).unwrap_or(f32::NAN).to_bits();
        self.lufs_m.store(bits(momentary), Ordering::Relaxed);
        self.lufs_s.store(bits(short), Ordering::Relaxed);
    }

    pub fn seek(&self, frame: u64) {
        self.seek_to.store(frame, Ordering::Relaxed);
        self.seek_pending.store(true, Ordering::Release);
        // Show the new position straight away, even before the callback picks it up.
        self.position.store(frame, Ordering::Relaxed);
    }
}
