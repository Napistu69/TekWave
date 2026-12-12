//! "tekwave diagnose" / "TekWave --diagnose": an offline self-check.
//! It prints facts (version, system, sound devices, codecs, FFmpeg) and then runs checks of
//! the whole engine on synthetic audio. Each check prints PASS or FAIL; the last line reads
//! "RESULT: PASS (n/n checks passed)" when everything works. It never touches the network.
use std::path::Path;
use std::time::Instant;

use tekwave_core::audio::{db_to_gain, sine};
use tekwave_core::edit::Edit;
use tekwave_core::history::History;
use tekwave_core::peaks::Peaks;
use tekwave_core::project::Eq3;
use tekwave_core::spectrogram::{row_freq, tile, SpecOptions};
use tekwave_core::store;
use tekwave_dsp::eq::Eq3Filter;
use tekwave_dsp::loudness::{self, Preset, Target};
use tekwave_io::ExportFormat;

use crate::session::ScratchDir;

pub struct Check {
    pub name: String,
    pub ok: bool,
    pub detail: String,
    pub ms: u128,
}

pub struct Report {
    pub facts: Vec<(String, String)>,
    pub checks: Vec<Check>,
    pub ok: bool,
}

impl Report {
    pub fn to_text(&self) -> String {
        let mut s = format!("TekWave {} self-check\n", tekwave_core::VERSION);
        for (k, v) in &self.facts {
            s.push_str(&format!("  {k:<16} {v}\n"));
        }
        s.push('\n');
        for c in &self.checks {
            s.push_str(&format!("{}  {:<30} {} ({} ms)\n", if c.ok { "PASS" } else { "FAIL" }, c.name, c.detail, c.ms));
        }
        let passed = self.checks.iter().filter(|c| c.ok).count();
        s.push_str(&format!("RESULT: {} ({passed}/{} checks passed)", if self.ok { "PASS" } else { "FAIL" }, self.checks.len()));
        s
    }
}

/// Crates that would let the app talk to the network, report on its user, or pull in ASIO.
pub const FORBIDDEN_CRATES: [&str; 18] = [
    "reqwest", "hyper", "ureq", "curl", "curl-sys", "isahc", "surf", "attohttpc", "minreq", "tokio-tungstenite", "sentry", "posthog-rs",
    "tauri-plugin-http", "tauri-plugin-shell", "tauri-plugin-updater", "tauri-plugin-websocket", "asio-sys", "midir",
];

fn ensure(cond: bool, msg: impl Into<String>) -> Result<(), String> {
    if cond { Ok(()) } else { Err(msg.into()) }
}

pub fn run_check(name: &str, f: impl FnOnce() -> Result<String, String>) -> Check {
    let t = Instant::now();
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| Err("crashed".into()));
    let ms = t.elapsed().as_millis();
    match r {
        Ok(detail) => Check { name: name.into(), ok: true, detail, ms },
        Err(detail) => Check { name: name.into(), ok: false, detail, ms },
    }
}

fn check_project(tmp: &Path) -> Result<String, String> {
    let dir = tmp.join("Demo.tekwave");
    let p = crate::demo::create(&dir, 48000)?;
    let (back, _) = store::open(&dir, tmp).map_err(|e| e.to_string())?;
    ensure(back == p, "folder project did not round-trip")?;
    let zip = tmp.join("Demo.tekwave.zip");
    store::save_zip(&p, &dir, &zip).map_err(|e| e.to_string())?;
    let un = tmp.join("unzipped");
    let (z, zdir) = store::open(&zip, &un).map_err(|e| e.to_string())?;
    ensure(z == p, "zip project did not round-trip")?;
    ensure(store::missing_assets(&z, &zdir).is_empty(), "zip is missing audio")?;
    Ok(format!("{} tracks, {} clips; folder and zip saved atomically and reopened identical", p.tracks.len(), p.clips.len()))
}

fn check_edits(tmp: &Path) -> Result<String, String> {
    let s = crate::session::open(&tmp.join("Demo.tekwave"))?;
    let mut p = s.project.clone();
    let mut h = History::new();
    let c = p.clips[0].id.clone();
    let at = p.clips[0].pos + p.clips[0].len / 2;
    let e = |r: tekwave_core::Result<tekwave_core::edit::Outcome>| r.map_err(|e| e.to_string());
    e(h.apply(&mut p, &Edit::Split { clips: vec![c.clone()], at }))?;
    e(h.apply(&mut p, &Edit::DeleteClips { clips: vec![c], ripple: true }))?;
    let first = p.clips[0].id.clone();
    e(h.apply(&mut p, &Edit::DuplicateClips { clips: vec![first] }))?;
    ensure(p.validate().is_ok(), "edits left the project invalid")?;
    while h.undo(&mut p).is_some() {}
    ensure(p == s.project, "undo did not restore the project exactly")?;
    Ok("split, ripple delete, duplicate, then undo back to the original exactly".into())
}

fn check_mix(tmp: &Path) -> Result<String, String> {
    let s = crate::session::open(&tmp.join("Demo.tekwave"))?;
    let assets = crate::session::load_audio(&s.project, &s.dir)?;
    let (a, r) = crate::render::mixdown(&s.project, &assets, Default::default())?;
    let (b, _) = crate::render::mixdown(&s.project, &assets, Default::default())?;
    ensure(a == b, "two renders differ (null test failed)")?;
    ensure(r.skipped.is_empty(), format!("clips skipped: {:?}", r.skipped))?;
    ensure(a.peak() > 0.05 && a.peak() < 1.0, format!("unexpected mix level {}", a.peak()))?;
    Ok(format!("{} of 3-track mix rendered twice, bit-identical; {}", crate::timecode(r.frames, r.rate), crate::render::lufs_text(&r.before)))
}

fn check_loudness() -> Result<String, String> {
    let a = sine(48000, 2, 1000.0, db_to_gain(-23.0), 48000 * 10);
    let l = loudness::measure(&a).integrated_lufs.ok_or("no loudness")?;
    ensure((l + 23.0).abs() < 0.1, format!("EBU reference tone read {l:.2} LUFS, not -23.0"))?;
    let mut b = sine(48000, 2, 440.0, 0.05, 48000 * 6);
    loudness::normalize(&mut b, Preset::Podcast.target()).ok_or("normalize failed")?;
    let after = loudness::measure(&b).integrated_lufs.ok_or("no loudness")?;
    ensure((after + 16.0).abs() < 0.1, format!("podcast preset reached {after:.2} LUFS"))?;
    let mut c = sine(48000, 1, 440.0, 0.2, 4800);
    loudness::normalize(&mut c, Target::Peak { db: -1.0 }).ok_or("peak normalize failed")?;
    ensure((20.0 * (c.peak() as f64).log10() + 1.0).abs() < 0.01, "peak preset missed -1 dBFS")?;
    Ok(format!("EBU R128 reference {l:.2} LUFS; podcast preset {after:.2} LUFS; peak -1.00 dBFS"))
}

fn check_eq() -> Result<String, String> {
    let p = Eq3 { mid_freq: 1000.0, mid_gain_db: 6.0, mid_q: 1.0, ..Eq3::default() };
    let a = sine(48000, 1, 1000.0, 0.25, 48000);
    let mut s = a.samples.clone();
    Eq3Filter::new(48000, p).process_buffer(&mut s, 1);
    let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
    let db = 20.0 * (rms(&s[24000..]) / rms(&a.samples[24000..])).log10();
    ensure((db - 6.0).abs() < 0.1, format!("+6 dB band measured {db:.2} dB"))?;
    Ok(format!("+6 dB at 1 kHz measured {db:+.2} dB"))
}

fn check_codecs(tmp: &Path) -> Result<String, String> {
    let a = sine(44100, 2, 440.0, 0.5, 22050);
    let mut done = Vec::new();
    for f in [ExportFormat::Wav16, ExportFormat::Wav24, ExportFormat::Wav32f, ExportFormat::Flac16, ExportFormat::Flac24] {
        let p = tmp.join(format!("codec.{}.{}", f.id(), f.extension()));
        tekwave_io::export(&a, &p, f, None)?;
        let b = tekwave_io::decode_file(&p)?;
        ensure(b.frames() == a.frames() && b.channels == 2 && b.rate == 44100, format!("{} came back wrong", f.label()))?;
        let err = a.samples.iter().zip(&b.samples).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
        ensure(err < 1e-4, format!("{} error {err}", f.label()))?;
        done.push(f.id());
    }
    let c = tekwave_io::conform(&a, 48000)?;
    ensure((c.frames() as i64 - 24000).abs() <= 1, "resampling changed the length")?;
    Ok(format!("{} written and read back; 44.1k to 48k resample", done.join(", ")))
}

fn check_views() -> Result<String, String> {
    let a = sine(48000, 1, 1000.0, 0.5, 48000);
    let pk = Peaks::build(&a);
    // A 4K-wide view of one second, and a zoomed-out view where every column spans two cycles.
    let wide = pk.query(&a, 0, 0, 48000, 3840);
    ensure(wide.len() == 3840 && wide.iter().all(|c| c.min <= c.max && c.max <= 0.5001), "4K waveform columns wrong")?;
    let cols = pk.query(&a, 0, 0, 48000, 400);
    ensure(cols.iter().all(|c| c.max > 0.45 && c.min < -0.45 && (c.rms - 0.3536).abs() < 0.02), "waveform peaks or RMS wrong")?;
    let t = tile(&a, 0, 48000, 16, SpecOptions::default());
    let best = (0..t.rows).max_by_key(|r| t.data[r * t.columns + 8]).unwrap_or(0);
    let f = row_freq(best, t.rows, 48000, true);
    ensure((850.0..1180.0).contains(&f), format!("spectrogram tone at {f:.0} Hz"))?;
    Ok(format!("{} zoom levels; 3840 4K columns; 1 kHz tone shown at {f:.0} Hz", pk.channels[0].len()))
}

fn check_ffmpeg_safety() -> Result<String, String> {
    ensure(tekwave_io::ffmpeg::encode_args(Path::new("http://example.com/x.wav"), Path::new("out.mp3"), ExportFormat::Mp3).is_err(), "a web address was accepted")?;
    let a = tekwave_io::ffmpeg::encode_args(Path::new("in.wav"), Path::new("out.mp3"), ExportFormat::Mp3)?;
    let s: Vec<String> = a.iter().map(|x| x.to_string_lossy().into_owned()).collect();
    let wl = s.iter().position(|x| x == "-protocol_whitelist").ok_or("no protocol whitelist")?;
    ensure(s[wl + 1] == "file,pipe" && s.contains(&"-nostdin".into()) && s.contains(&"-y".into()), "safety flags missing")?;
    Ok("web addresses refused; -y -nostdin -protocol_whitelist file,pipe on every call".into())
}

fn check_offline(linked: &str) -> Result<String, String> {
    let names: Vec<&str> = linked.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    ensure(names.len() > 20, "the linked-crate list is missing, so this cannot be checked")?;
    let bad: Vec<&str> = names.iter().copied().filter(|n| FORBIDDEN_CRATES.contains(n)).collect();
    ensure(bad.is_empty(), format!("network, telemetry, ASIO or MIDI code linked in: {}", bad.join(", ")))?;
    ensure(names.contains(&"cpal"), "audio engine missing from the build")?;
    Ok(format!("{} crates linked; no network, telemetry, ASIO or MIDI crate", names.len()))
}

/// Facts about this computer. Lists devices only; nothing is opened or recorded.
pub fn facts(ffmpeg_path: Option<&str>) -> Vec<(String, String)> {
    let mut f = vec![
        ("Version".to_string(), format!("TekWave {} (MIT)", tekwave_core::VERSION)),
        ("System".to_string(), format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)),
    ];
    let d = tekwave_engine::list_devices();
    f.push(("Audio system".into(), format!("{} (ASIO off)", d.host)));
    let fmt = |v: &[tekwave_engine::DeviceInfo]| {
        if v.is_empty() {
            "none found".to_string()
        } else {
            v.iter().map(|x| format!("{}{} ({} ch, {} Hz)", if x.is_default { "* " } else { "" }, x.name, x.channels, x.sample_rate)).collect::<Vec<_>>().join("; ")
        }
    };
    f.push(("Inputs".into(), fmt(&d.inputs)));
    f.push(("Outputs".into(), fmt(&d.outputs)));
    f.push(("Opens".into(), "WAV, FLAC, MP3, Ogg Vorbis, AAC/M4A, ALAC, AIFF (built in)".into()));
    let ff = tekwave_io::ffmpeg::find(ffmpeg_path);
    let builtin = "WAV 16/24/32f, FLAC 16/24 (built in)";
    match &ff {
        Some(ff) => {
            let extra: Vec<&str> = ff.export_formats().iter().map(|x| x.id()).collect();
            f.push(("Exports".into(), format!("{builtin}; via FFmpeg: {}", if extra.is_empty() { "none".into() } else { extra.join(", ") })));
            f.push(("FFmpeg".into(), format!("{} at {}", ff.version, ff.path.display())));
        }
        None => {
            f.push(("Exports".into(), builtin.into()));
            f.push(("FFmpeg".into(), "not found (optional: adds MP3, Opus, Ogg, M4A export)".into()));
        }
    }
    f.push(("Network".into(), "none: TekWave makes no network connections".into()));
    f
}

/// Run every check. extra lets the app add its own (window configuration) checks.
pub fn run(linked: &str, ffmpeg_path: Option<&str>, extra: Vec<Check>) -> Report {
    let facts = facts(ffmpeg_path);
    let mut checks = Vec::new();
    match ScratchDir::new("diagnose") {
        Ok(tmp) => {
            let t = tmp.0.clone();
            checks.push(run_check("Project save and open", || check_project(&t)));
            checks.push(run_check("Edits and undo", || check_edits(&t)));
            checks.push(run_check("Mixer (null test)", || check_mix(&t)));
            checks.push(run_check("WAV and FLAC round trip", || check_codecs(&t)));
        }
        Err(e) => checks.push(Check { name: "Scratch folder".into(), ok: false, detail: e.to_string(), ms: 0 }),
    }
    checks.push(run_check("Loudness (EBU R128)", check_loudness));
    checks.push(run_check("3-band EQ", check_eq));
    checks.push(run_check("Waveform and spectrogram", check_views));
    checks.push(run_check("FFmpeg safety", check_ffmpeg_safety));
    checks.push(run_check("Offline build", || check_offline(linked)));
    checks.extend(extra);
    let ok = checks.iter().all(|c| c.ok);
    Report { facts, checks, ok }
}
