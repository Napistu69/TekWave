//! Loudness: EBU R128 integrated LUFS and true peak via the ebur128 crate, plus normalisation.
use ebur128::{EbuR128, Mode};
use tekwave_core::audio::{db_to_gain, gain_to_db, AudioBuffer};

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Measurement {
    /// Integrated loudness in LUFS (None for silence).
    pub integrated_lufs: Option<f64>,
    /// Highest sample, in dBFS.
    pub sample_peak_db: f64,
    /// Highest true (inter-sample) peak, in dBTP.
    pub true_peak_db: f64,
    /// Plain RMS level of the whole programme, in dBFS (power averaged over channels, no
    /// weighting or gating: the measure audiobook sites such as ACX ask for). -120 for silence.
    pub rms_db: f64,
}

/// Named targets offered in the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Preset {
    Podcast,
    Streaming,
    Broadcast,
    Peak,
}

impl Preset {
    pub const ALL: [Preset; 4] = [Preset::Podcast, Preset::Streaming, Preset::Broadcast, Preset::Peak];
    pub fn label(self) -> &'static str {
        match self {
            Preset::Podcast => "Podcast (-16 LUFS)",
            Preset::Streaming => "Streaming (-14 LUFS)",
            Preset::Broadcast => "Broadcast EBU R128 (-23 LUFS)",
            Preset::Peak => "Peak (-1 dBFS)",
        }
    }
    pub fn target(self) -> Target {
        match self {
            Preset::Podcast => Target::Lufs { lufs: -16.0, ceiling_db: Some(-1.0) },
            Preset::Streaming => Target::Lufs { lufs: -14.0, ceiling_db: Some(-1.0) },
            Preset::Broadcast => Target::Lufs { lufs: -23.0, ceiling_db: Some(-1.0) },
            Preset::Peak => Target::Peak { db: -1.0 },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    /// Integrated loudness, with an optional true-peak ceiling the gain will not push past.
    Lufs { lufs: f64, ceiling_db: Option<f64> },
    /// Highest sample at this level.
    Peak { db: f64 },
    /// Plain RMS level, with an optional true-peak ceiling the gain will not push past.
    Rms { db: f64, ceiling_db: Option<f64> },
}

pub fn measure(audio: &AudioBuffer) -> Measurement {
    let ch = audio.channels as u32;
    let mut m = match EbuR128::new(ch, audio.rate, Mode::I | Mode::TRUE_PEAK | Mode::SAMPLE_PEAK) {
        Ok(m) => m,
        Err(_) => return Measurement { integrated_lufs: None, sample_peak_db: gain_to_db(audio.peak()) as f64, true_peak_db: gain_to_db(audio.peak()) as f64, rms_db: rms_db(audio) },
    };
    // Feed in blocks so memory use stays flat for long programmes.
    let block = 48000 * audio.channels as usize;
    for chunk in audio.samples.chunks(block) {
        let _ = m.add_frames_f32(chunk);
    }
    let lufs = m.loudness_global().ok().filter(|v| v.is_finite());
    let tp = (0..ch).filter_map(|c| m.true_peak(c).ok()).fold(0.0f64, f64::max);
    let sp = (0..ch).filter_map(|c| m.sample_peak(c).ok()).fold(0.0f64, f64::max);
    let to_db = |v: f64| if v > 1e-9 { 20.0 * v.log10() } else { -120.0 };
    Measurement { integrated_lufs: lufs, sample_peak_db: to_db(sp), true_peak_db: to_db(tp), rms_db: rms_db(audio) }
}

/// RMS of every sample (all channels), in dBFS; -120 for silence or nothing.
pub fn rms_db(audio: &AudioBuffer) -> f64 {
    if audio.samples.is_empty() {
        return -120.0;
    }
    let ms = audio.samples.iter().map(|&v| (v as f64) * (v as f64)).sum::<f64>() / audio.samples.len() as f64;
    if ms > 1e-12 { 10.0 * ms.log10() } else { -120.0 }
}

fn capped(g: f64, peak: f64, ceiling_db: Option<f64>) -> (f64, bool) {
    match ceiling_db {
        Some(c) if g > c - peak => (c - peak, true),
        _ => (g, false),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NormalizeReport {
    pub gain_db: f64,
    pub before: Measurement,
    /// True when the peak ceiling stopped the gain short of the loudness target.
    pub peak_limited: bool,
}

/// The gain (dB) that reaches a target, given a measurement. None when the audio is silent.
pub fn gain_for(m: &Measurement, target: Target) -> Option<(f64, bool)> {
    match target {
        Target::Peak { db } => (m.sample_peak_db > -119.0).then_some((db - m.sample_peak_db, false)),
        Target::Lufs { lufs, ceiling_db } => Some(capped(lufs - m.integrated_lufs?, m.true_peak_db, ceiling_db)),
        Target::Rms { db, ceiling_db } => (m.rms_db > -119.0).then(|| capped(db - m.rms_db, m.true_peak_db, ceiling_db)),
    }
}

/// Measure and apply gain in place.
pub fn normalize(audio: &mut AudioBuffer, target: Target) -> Option<NormalizeReport> {
    let before = measure(audio);
    let (g, limited) = gain_for(&before, target)?;
    let lin = db_to_gain(g as f32);
    for s in audio.samples.iter_mut() {
        *s *= lin;
    }
    Some(NormalizeReport { gain_db: g, before, peak_limited: limited })
}
