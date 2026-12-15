use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use tekwave_core::audio::AudioBuffer;
use tekwave_core::project::Project;
use tekwave_dsp::loudness::{self, Measurement, Target};
use tekwave_dsp::mixer::{render_range, MixGraph};
use tekwave_io::ffmpeg::Ffmpeg;
use tekwave_io::{Dither, ExportFormat};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RenderOptions {
    pub start: Option<u64>,
    pub end: Option<u64>,
    /// Integrated loudness target in LUFS (with a -1 dBTP ceiling).
    pub lufs: Option<f64>,
    /// Peak target in dBFS (used when no LUFS target is given).
    pub peak_db: Option<f64>,
    /// Plain RMS target in dBFS (used when no LUFS target is given; beats peak).
    pub rms_db: Option<f64>,
    /// True-peak ceiling for LUFS and RMS targets (default -1 dBTP).
    pub ceiling_db: Option<f64>,
    /// Rounding for 16/24-bit files (TPDF unless chosen otherwise).
    pub dither: Dither,
}

/// A ready-made export: format, level target and dither in one choice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExportPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub format: ExportFormat,
    pub lufs: Option<f64>,
    pub peak_db: Option<f64>,
    pub rms_db: Option<f64>,
    pub ceiling_db: Option<f64>,
    pub dither: Dither,
    pub note: &'static str,
}

pub const PRESETS: [ExportPreset; 7] = [
    ExportPreset { id: "podcast", label: "Podcast", format: ExportFormat::Mp3, lufs: Some(-16.0), peak_db: None, rms_db: None, ceiling_db: None, dither: Dither::Tpdf, note: "MP3 at -16 LUFS, peaks under -1 dB (Apple Podcasts, Spotify). Needs FFmpeg." },
    ExportPreset { id: "streaming", label: "Music streaming", format: ExportFormat::Wav24, lufs: Some(-14.0), peak_db: None, rms_db: None, ceiling_db: None, dither: Dither::Tpdf, note: "WAV 24-bit at -14 LUFS, the level most streaming services play at." },
    ExportPreset { id: "broadcast", label: "Broadcast (EBU R128)", format: ExportFormat::Wav24, lufs: Some(-23.0), peak_db: None, rms_db: None, ceiling_db: None, dither: Dither::Tpdf, note: "WAV 24-bit at -23 LUFS for radio and TV." },
    ExportPreset { id: "master16", label: "16-bit master", format: ExportFormat::Wav16, lufs: None, peak_db: Some(-1.0), rms_db: None, ceiling_db: None, dither: Dither::Shaped, note: "WAV 16-bit, peaks at -1 dB, noise-shaped dither for the quietest hiss. Keeps the project's sample rate." },
    ExportPreset { id: "share", label: "Lossless share", format: ExportFormat::Flac16, lufs: Some(-14.0), peak_db: None, rms_db: None, ceiling_db: None, dither: Dither::Shaped, note: "FLAC 16-bit at -14 LUFS: small files, no quality loss you can hear." },
    ExportPreset { id: "audiobook", label: "Audiobook (ACX)", format: ExportFormat::Mp3, lufs: None, peak_db: None, rms_db: Some(-20.0), ceiling_db: Some(-3.0), dither: Dither::Tpdf, note: "MP3 at -20 dB RMS with peaks under -3 dB, inside Audible/ACX limits (-23 to -18 dB RMS). Needs FFmpeg." },
    ExportPreset { id: "archive", label: "Archive", format: ExportFormat::Wav32f, lufs: None, peak_db: None, rms_db: None, ceiling_db: None, dither: Dither::None, note: "WAV 32-bit float, exactly as mixed. Nothing rounded, nothing changed." },
];

pub fn preset(id: &str) -> Option<ExportPreset> {
    PRESETS.into_iter().find(|p| p.id.eq_ignore_ascii_case(id.trim()))
}

#[derive(Clone, Debug, PartialEq)]
pub struct RenderReport {
    pub frames: u64,
    pub rate: u32,
    pub before: Measurement,
    pub after: Measurement,
    pub gain_db: f64,
    pub peak_limited: bool,
    pub skipped: Vec<String>,
}

/// Mix the project (or a range) to stereo and apply the loudness or peak target.
pub fn mixdown(p: &Project, assets: &HashMap<String, Arc<AudioBuffer>>, opts: RenderOptions) -> Result<(AudioBuffer, RenderReport), String> {
    let (mut g, skipped) = MixGraph::build(p, assets);
    let start = opts.start.unwrap_or(0);
    let end = opts.end.unwrap_or(g.length);
    if end <= start {
        return Err("There is nothing to render: the project has no clips (or the range is empty).".into());
    }
    let (mut audio, _) = render_range(&mut g, start, end);
    let before = loudness::measure(&audio);
    let ceiling_db = Some(opts.ceiling_db.unwrap_or(-1.0));
    let target = match (opts.lufs, opts.rms_db, opts.peak_db) {
        (Some(l), _, _) => Some(Target::Lufs { lufs: l, ceiling_db }),
        (None, Some(db), _) => Some(Target::Rms { db, ceiling_db }),
        (None, None, Some(db)) => Some(Target::Peak { db }),
        _ => None,
    };
    let (gain_db, limited) = match target {
        Some(t) => match loudness::normalize(&mut audio, t) {
            Some(r) => (r.gain_db, r.peak_limited),
            None => (0.0, false),
        },
        None => (0.0, false),
    };
    let after = if target.is_some() { loudness::measure(&audio) } else { before };
    let frames = audio.frames() as u64;
    Ok((audio, RenderReport { frames, rate: p.sample_rate, before, after, gain_db, peak_limited: limited, skipped }))
}

/// Mix down and write the file.
pub fn export_mix(p: &Project, assets: &HashMap<String, Arc<AudioBuffer>>, out: &Path, format: ExportFormat, opts: RenderOptions, ff: Option<&Ffmpeg>) -> Result<RenderReport, String> {
    let (audio, report) = mixdown(p, assets, opts)?;
    tekwave_io::export_with(&audio, out, format, ff, opts.dither)?;
    Ok(report)
}

pub fn lufs_text(m: &Measurement) -> String {
    match m.integrated_lufs {
        Some(l) => format!("{l:.1} LUFS"),
        None => "silent".into(),
    }
}
