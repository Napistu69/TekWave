use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use tekwave_core::audio::AudioBuffer;
use tekwave_core::project::Project;
use tekwave_dsp::loudness::{self, Measurement, Target};
use tekwave_dsp::mixer::{render_range, MixGraph};
use tekwave_io::ffmpeg::Ffmpeg;
use tekwave_io::ExportFormat;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RenderOptions {
    pub start: Option<u64>,
    pub end: Option<u64>,
    /// Integrated loudness target in LUFS (with a -1 dBTP ceiling).
    pub lufs: Option<f64>,
    /// Peak target in dBFS (used when no LUFS target is given).
    pub peak_db: Option<f64>,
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
    let target = match (opts.lufs, opts.peak_db) {
        (Some(l), _) => Some(Target::Lufs { lufs: l, ceiling_db: Some(-1.0) }),
        (None, Some(db)) => Some(Target::Peak { db }),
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
    tekwave_io::export(&audio, out, format, ff)?;
    Ok(report)
}

pub fn lufs_text(m: &Measurement) -> String {
    match m.integrated_lufs {
        Some(l) => format!("{l:.1} LUFS"),
        None => "silent".into(),
    }
}
