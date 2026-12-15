//! The "tekwave" command.
use std::path::{Path, PathBuf};

use tekwave_io::{Dither, ExportFormat};

use crate::render::{lufs_text, RenderOptions};

pub const HELP: &str = "TekWave command line (offline, no network)

Usage:
  tekwave render <project> -o <out.wav|out.flac|...> [--format wav16|wav24|wav32f|flac16|flac24|mp3|opus|ogg|m4a]
                 [--preset podcast|streaming|broadcast|master16|share|audiobook|archive]
                 [--lufs -16 | --rms -20 | --peak -1] [--ceiling -1] [--dither tpdf|shaped|none] [--start SECONDS] [--end SECONDS] [--ffmpeg PATH]
  tekwave info <project>
  tekwave demo <new-folder.tekwave | new-file.tekwave.zip>
  tekwave diagnose [--ffmpeg PATH]
  tekwave --version

<project> is a .tekwave folder, its project.json, or a .tekwave.zip file.
--lufs sets integrated loudness (podcast -16, streaming -14, broadcast -23) with a -1 dBTP ceiling.
--peak sets the highest sample in dBFS instead.
--rms sets the plain RMS level in dBFS (audiobooks: ACX wants -23 to -18).
--ceiling is the true-peak limit for --lufs and --rms (default -1).
--preset picks format, level and dither in one go; --format, --lufs, --peak and --dither override it.
--dither: tpdf (default), shaped (noise-shaped, quietest hiss for 16-bit) or none.";

/// Run with the arguments after the program name. Returns (exit code, text to print).
pub fn run(args: &[String], linked: &str) -> (i32, String) {
    let Some(cmd) = args.first() else { return (2, HELP.into()) };
    let rest = &args[1..];
    let res = match cmd.as_str() {
        "render" => render(rest),
        "info" => info(rest),
        "demo" => demo(rest),
        "diagnose" | "--diagnose" => {
            let ff = flag(rest, "--ffmpeg");
            let r = crate::diagnose::run(linked, ff.as_deref(), Vec::new());
            return (if r.ok { 0 } else { 1 }, r.to_text());
        }
        "--version" | "-V" | "version" => Ok(format!("TekWave {}", tekwave_core::VERSION)),
        "help" | "--help" | "-h" => Ok(HELP.into()),
        other => Err(format!("Unknown command \"{other}\".\n\n{HELP}")),
    };
    match res {
        Ok(t) => (0, t),
        Err(e) => (1, format!("Error: {e}")),
    }
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn positional(args: &[String]) -> Vec<&String> {
    let takes_value = ["-o", "--out", "--format", "--lufs", "--peak", "--start", "--end", "--ffmpeg", "--preset", "--dither", "--rms", "--ceiling"];
    let mut out = Vec::new();
    let mut skip = false;
    for a in args {
        if skip {
            skip = false;
            continue;
        }
        if takes_value.contains(&a.as_str()) {
            skip = true;
            continue;
        }
        out.push(a);
    }
    out
}

fn num(args: &[String], name: &str) -> Result<Option<f64>, String> {
    match flag(args, name) {
        Some(v) => v.parse::<f64>().map(Some).map_err(|_| format!("{name} needs a number, not \"{v}\"")),
        None => Ok(None),
    }
}

fn render(args: &[String]) -> Result<String, String> {
    let project = positional(args).first().map(|s| PathBuf::from(s.as_str())).ok_or("render needs a project path")?;
    let out = flag(args, "-o").or_else(|| flag(args, "--out")).map(PathBuf::from).ok_or("render needs -o <output file>")?;
    let preset = match flag(args, "--preset") {
        Some(id) => Some(crate::render::preset(&id).ok_or(format!("unknown preset \"{id}\" (podcast, streaming, broadcast, master16, share, audiobook, archive)"))?),
        None => None,
    };
    let format = match (flag(args, "--format"), preset) {
        (Some(f), _) => ExportFormat::parse(&f).ok_or(format!("unknown format \"{f}\""))?,
        (None, Some(p)) => p.format,
        (None, None) => ExportFormat::from_path(&out).ok_or("add --format, or end the output name in .wav, .flac, .mp3, .opus, .ogg or .m4a")?,
    };
    let dither = match (flag(args, "--dither"), preset) {
        (Some(d), _) => Dither::parse(&d).ok_or(format!("unknown dither \"{d}\" (tpdf, shaped, none)"))?,
        (None, Some(p)) => p.dither,
        (None, None) => Dither::Tpdf,
    };
    let (given_lufs, given_rms, given_peak) = (num(args, "--lufs")?, num(args, "--rms")?, num(args, "--peak")?);
    let (lufs, rms, peak, preset_ceiling) = match (given_lufs, given_rms, given_peak, preset) {
        (None, None, None, Some(p)) => (p.lufs, p.rms_db, p.peak_db, p.ceiling_db),
        _ => (given_lufs, given_rms, given_peak, None),
    };
    if let Some(r) = rms {
        if !(-60.0..=0.0).contains(&r) {
            return Err("--rms should be between -60 and 0 dBFS (audiobooks -20)".into());
        }
    }
    let ceiling = num(args, "--ceiling")?.or(preset_ceiling).map(|c| c.clamp(-30.0, 0.0));
    if let Some(l) = lufs {
        if !(-40.0..=-5.0).contains(&l) {
            return Err("--lufs should be between -40 and -5 (podcast -16, streaming -14, broadcast -23)".into());
        }
    }
    let ff_path = flag(args, "--ffmpeg");
    let ff = if format.needs_ffmpeg() {
        Some(tekwave_io::ffmpeg::find(ff_path.as_deref()).ok_or("this format needs FFmpeg, which was not found (use --ffmpeg PATH, or export WAV/FLAC)")?)
    } else {
        None
    };
    let s = crate::session::open(&project)?;
    let rate = s.project.sample_rate as f64;
    let opts = RenderOptions {
        start: num(args, "--start")?.map(|v| (v.max(0.0) * rate) as u64),
        end: num(args, "--end")?.map(|v| (v.max(0.0) * rate) as u64),
        lufs,
        peak_db: peak,
        rms_db: rms,
        ceiling_db: ceiling,
        dither,
    };
    let assets = crate::session::load_audio(&s.project, &s.dir)?;
    let r = crate::render::export_mix(&s.project, &assets, &out, format, opts, ff.as_ref())?;
    let mut t = format!("Rendered {} of \"{}\" to {} ({}).", crate::timecode(r.frames, r.rate), s.project.name, out.display(), format.label());
    t.push_str(&format!("\nLoudness: {}", lufs_text(&r.before)));
    if lufs.is_some() || rms.is_some() || peak.is_some() {
        t.push_str(&format!(" -> {} (gain {:+.1} dB)", lufs_text(&r.after), r.gain_db));
        if r.peak_limited {
            t.push_str(&format!(" (held back by the {:.0} dBTP peak ceiling)", ceiling.unwrap_or(-1.0)));
        }
    }
    t.push_str(&format!(", true peak {:.1} dBTP, RMS {:.1} dB", r.after.true_peak_db, r.after.rms_db));
    if !r.skipped.is_empty() {
        t.push_str(&format!("\nSkipped: {}", r.skipped.join(", ")));
    }
    Ok(t)
}

fn info(args: &[String]) -> Result<String, String> {
    let project = positional(args).first().map(|s| PathBuf::from(s.as_str())).ok_or("info needs a project path")?;
    let s = crate::session::open(&project)?;
    let p = &s.project;
    let mut t = format!("\"{}\": TekWave project v{}, {} Hz, length {}\n", p.name, p.version, p.sample_rate, crate::timecode(p.length(), p.sample_rate));
    t.push_str(&format!("{} tracks, {} clips, {} audio files, {} markers\n", p.tracks.len(), p.clips.len(), p.assets.len(), p.markers.len()));
    for tr in &p.tracks {
        let n = p.clips.iter().filter(|c| c.track == tr.id).count();
        let mut flags = Vec::new();
        if tr.mute {
            flags.push("muted");
        }
        if tr.solo {
            flags.push("solo");
        }
        if tr.inserts.iter().any(|i| i.enabled) {
            flags.push("effects");
        }
        t.push_str(&format!("  {:<14} {} clip(s), {:+.1} dB, pan {:+.2}{}\n", tr.name, n, tr.gain_db, tr.pan, if flags.is_empty() { String::new() } else { format!(" [{}]", flags.join(", ")) }));
    }
    for m in &p.markers {
        t.push_str(&format!("  marker {} \"{}\"\n", crate::timecode(m.pos, p.sample_rate), m.text));
    }
    let missing = tekwave_core::store::missing_assets(p, &s.dir);
    if missing.is_empty() {
        t.push_str("All audio files present.");
    } else {
        t.push_str(&format!("Missing audio files: {}", missing.join(", ")));
    }
    Ok(t)
}

fn demo(args: &[String]) -> Result<String, String> {
    let dest = positional(args).first().map(|s| PathBuf::from(s.as_str())).ok_or("demo needs a destination, e.g. Demo.tekwave")?;
    let p = crate::demo::create(Path::new(&dest), 48000)?;
    Ok(format!("Created \"{}\" at {} ({} tracks, {}).", p.name, dest.display(), p.tracks.len(), crate::timecode(p.length(), p.sample_rate)))
}
