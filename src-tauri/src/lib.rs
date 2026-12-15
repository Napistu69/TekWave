//! TekWave desktop shell: the command bridge between the window and the audio crates.
//! The project lives in doc.rs; the real-time engine lives in tekwave-engine. Every command
//! here is a thin wrapper round an AppState method, so the whole bridge is tested without a
//! window. The only door to the browser is open_external_url, which accepts nothing but
//! TekWave's own GitHub pages, overseer.ae and the FFmpeg download page.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use tauri::ipc::Response;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;
use tekwave_cli::diagnose::{run_check, Report};
use tekwave_cli::render::{self, RenderOptions};
use tekwave_core::edit::{Edit, Outcome};
use tekwave_core::project::SAMPLE_RATES;
use tekwave_core::settings::Settings;
use tekwave_core::spectrogram::{self, SpecOptions};
use tekwave_dsp::loudness::{self, Measurement};
use tekwave_engine::{DeviceList, Engine, OutputInfo};
use tekwave_io::ffmpeg::{self, Ffmpeg};
use tekwave_io::ExportFormat;

pub mod doc;
use doc::{ClipFx, CmdResult, Doc, ProjectView, SaveKind};

pub const TAURI_CONF: &str = include_str!("../tauri.conf.json");
pub const CAPABILITIES: &str = include_str!("../capabilities/default.json");
pub const LINKED_CRATES: &str = include_str!(concat!(env!("OUT_DIR"), "/linked-crates.txt"));
pub const LINKS: [&str; 4] = ["https://github.com/Napistu69/TekWave", "https://github.com/Napistu69/TekWave/releases", "https://overseer.ae", "https://ffmpeg.org/download.html"];

/// The headless self-test behind "TekWave --diagnose": the nine engine checks plus the window.
pub fn diagnose() -> Report {
    let extra = vec![run_check("Window and permissions", || check_window_config(TAURI_CONF, CAPABILITIES))];
    tekwave_cli::diagnose::run(LINKED_CRATES, None, extra)
}

/// Frameless, offline window; no network, shell, file-system or opener permission.
pub fn check_window_config(conf: &str, caps: &str) -> Result<String, String> {
    let v: serde_json::Value = serde_json::from_str(conf).map_err(|e| format!("tauri.conf.json: {e}"))?;
    let w = &v["app"]["windows"][0];
    if w["decorations"] != serde_json::json!(false) || w["shadow"] != serde_json::json!(false) {
        return Err("the window must be frameless (decorations and shadow off)".into());
    }
    if v["productName"] != serde_json::json!("TekWave") || v["version"].as_str() != Some(tekwave_core::VERSION) {
        return Err("product name or version does not match".into());
    }
    let csp = v["app"]["security"]["csp"].as_str().unwrap_or("");
    if csp.is_empty() || csp.contains("https:") || csp.contains("http://*") {
        return Err(format!("content policy allows the network: {csp}"));
    }
    let c: serde_json::Value = serde_json::from_str(caps).map_err(|e| format!("capabilities: {e}"))?;
    let perms = c["permissions"].to_string();
    for bad in ["opener", "http", "shell", "fs:", "clipboard", "updater"] {
        if perms.contains(bad) {
            return Err(format!("window permission \"{bad}\" is not allowed"));
        }
    }
    Ok("frameless 34px glass window; no network, shell, file or opener permission".into())
}

fn busy() -> String {
    "TekWave is busy; try again.".into()
}

fn lock<T>(m: &Mutex<T>) -> CmdResult<MutexGuard<'_, T>> {
    m.lock().map_err(|_| busy())
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct EditResult {
    pub view: ProjectView,
    pub outcome: Outcome,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub view: ProjectView,
    pub clips: Vec<String>,
    pub errors: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FxResult {
    pub view: ProjectView,
    pub note: String,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ExportRequest {
    pub path: String,
    /// wav16, wav24, wav32f, flac16, flac24, mp3, opus, ogg, m4a
    pub format: String,
    pub lufs: Option<f64>,
    pub peak_db: Option<f64>,
    pub start: Option<u64>,
    pub end: Option<u64>,
    /// tpdf (default), shaped or none; used for 16- and 24-bit files.
    pub dither: Option<String>,
    /// Plain RMS target (dBFS), used when lufs is not set.
    pub rms_db: Option<f64>,
    /// True-peak ceiling for LUFS/RMS targets (default -1).
    pub ceiling_db: Option<f64>,
}

/// An export preset as the window sees it.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PresetView {
    pub id: String,
    pub label: String,
    pub format: String,
    pub lufs: Option<f64>,
    pub peak_db: Option<f64>,
    pub rms_db: Option<f64>,
    pub ceiling_db: Option<f64>,
    pub dither: String,
    pub note: String,
}

pub fn export_preset_views() -> Vec<PresetView> {
    tekwave_cli::render::PRESETS
        .iter()
        .map(|p| PresetView { id: p.id.into(), label: p.label.into(), format: p.format.id().into(), lufs: p.lufs, peak_db: p.peak_db, rms_db: p.rms_db, ceiling_db: p.ceiling_db, dither: p.dither.id().into(), note: p.note.into() })
        .collect()
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ExportReport {
    pub path: String,
    pub format: String,
    pub seconds: f64,
    pub before: Measurement,
    pub after: Measurement,
    pub gain_db: f64,
    pub peak_limited: bool,
    pub skipped: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FfmpegStatus {
    pub found: bool,
    pub path: Option<String>,
    pub version: Option<String>,
    /// Every export format usable right now (built-in ones always included).
    pub formats: Vec<String>,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Meter {
    pub peak: [f32; 2],
    pub rms: [f32; 2],
    pub clipped: bool,
    /// Live loudness of what is playing (master only): last 400 ms and last 3 s, LUFS.
    pub lufs_momentary: Option<f32>,
    pub lufs_short: Option<f32>,
}

/// How far one track's (or the master's) gates, compressors and limiters turned it down.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GainReduction {
    /// Track id, or "master".
    pub target: String,
    /// dB of reduction since the last reading (0 = none).
    pub db: f32,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TransportState {
    pub position: u64,
    pub rate: u32,
    pub length: u64,
    pub playing: bool,
    pub recording: bool,
    pub recorded_frames: u64,
    pub loop_on: bool,
    pub loop_start: u64,
    pub loop_end: u64,
    pub master: Meter,
    pub input: Meter,
    pub output: Option<OutputInfo>,
    /// Gain-reduction meters: one per track with a reading (graph order = project order), and the master.
    pub gain_reduction: Vec<GainReduction>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DiagnoseSummary {
    pub ok: bool,
    pub passed: usize,
    pub total: usize,
    pub text: String,
}

/// Pair the engine's per-track readings (project track order) with track ids. Tracks past the
/// meter limit get no reading; the master is always last.
pub fn gain_reductions(ids: &[String], m: &tekwave_engine::Meters) -> Vec<GainReduction> {
    let mut v: Vec<GainReduction> = ids.iter().zip(m.gr_tracks.iter()).map(|(id, &db)| GainReduction { target: id.clone(), db }).collect();
    v.push(GainReduction { target: "master".into(), db: m.gr_master });
    v
}

/// Everything the window talks to. Lock order is always doc, then engine.
pub struct AppState {
    pub doc: Mutex<Doc>,
    pub engine: Mutex<Engine>,
    pub settings: Mutex<Settings>,
    pub data_dir: PathBuf,
    takes: AtomicU32,
    out_rate: AtomicU32,
}

impl AppState {
    pub fn new(data_dir: PathBuf, settings: Settings) -> CmdResult<AppState> {
        let sessions = data_dir.join("sessions");
        let doc = Doc::new(&sessions, "Untitled", settings.default_sample_rate)?;
        let engine = Engine::new(doc.project.sample_rate);
        let st = AppState { doc: Mutex::new(doc), engine: Mutex::new(engine), settings: Mutex::new(settings), data_dir, takes: AtomicU32::new(0), out_rate: AtomicU32::new(0) };
        st.refresh_graph()?;
        Ok(st)
    }

    pub fn sessions_dir(&self) -> PathBuf {
        self.data_dir.join("sessions")
    }
    fn settings_path(&self) -> PathBuf {
        self.data_dir.join("settings.json")
    }

    pub fn ffmpeg(&self) -> Option<Ffmpeg> {
        let custom = lock(&self.settings).ok()?.ffmpeg_path.clone();
        ffmpeg::find(if custom.is_empty() { None } else { Some(custom.as_str()) })
    }

    /// Hand the current mix to the audio callback (after every change).
    fn sync(&self, doc: &Doc) -> CmdResult<()> {
        lock(&self.engine)?.set_graph(doc.graph());
        Ok(())
    }

    pub fn refresh_graph(&self) -> CmdResult<()> {
        let d = lock(&self.doc)?;
        self.sync(&d)
    }

    pub fn view(&self) -> CmdResult<ProjectView> {
        Ok(lock(&self.doc)?.view())
    }

    /// Swap in a different project: stop the transport, reopen the output at its rate later.
    fn replace(&self, new_doc: Doc) -> CmdResult<ProjectView> {
        let mut d = lock(&self.doc)?;
        {
            let mut e = lock(&self.engine)?;
            if e.is_recording() {
                return Err("Stop recording first.".into());
            }
            e.stop();
            e.seek(0);
            e.set_loop(false, 0, 0);
            if self.out_rate.load(Ordering::Relaxed) != new_doc.project.sample_rate {
                e.close_output();
                self.out_rate.store(0, Ordering::Relaxed);
            }
        }
        *d = new_doc;
        self.sync(&d)?;
        if let Some(p) = d.save.as_ref().map(|s| s.path.clone()) {
            self.remember(&p);
        }
        Ok(d.view())
    }

    fn remember(&self, p: &Path) {
        if let Ok(mut s) = self.settings.lock() {
            if !s.remember_recent {
                return;
            }
            let p = p.display().to_string();
            s.recent.retain(|r| *r != p);
            s.recent.insert(0, p);
            s.recent.truncate(12);
            let _ = s.save(&self.settings_path());
        }
    }

    pub fn new_project(&self, name: Option<String>, rate: Option<u32>) -> CmdResult<ProjectView> {
        let rate = rate.filter(|r| SAMPLE_RATES.contains(r)).unwrap_or(lock(&self.settings)?.default_sample_rate);
        let name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| "Untitled".into());
        self.replace(Doc::new(&self.sessions_dir(), &name, rate)?)
    }

    pub fn open_project(&self, path: &Path) -> CmdResult<ProjectView> {
        self.replace(Doc::open(path, &self.sessions_dir())?)
    }

    pub fn create_demo(&self) -> CmdResult<ProjectView> {
        let rate = lock(&self.settings)?.default_sample_rate;
        let mut d = Doc::new(&self.sessions_dir(), "TekWave demo", rate)?;
        d.project = tekwave_cli::demo::build_into(&d.dir, rate)?;
        d.history.clear();
        d.load_all_audio();
        self.replace(d)
    }

    pub fn save_project(&self) -> CmdResult<String> {
        let out = lock(&self.doc)?.save()?;
        self.remember(Path::new(&out));
        Ok(out)
    }

    /// A path ending in .zip saves one zip file; anything else saves a project folder.
    pub fn save_project_as(&self, path: &Path) -> CmdResult<String> {
        let kind = if tekwave_core::store::is_zip(path) { SaveKind::Zip } else { SaveKind::Folder };
        let out = lock(&self.doc)?.save_to(path, kind)?;
        self.remember(Path::new(&out));
        Ok(out)
    }

    pub fn apply_edit(&self, e: &Edit) -> CmdResult<EditResult> {
        let mut d = lock(&self.doc)?;
        let outcome = d.edit(e)?;
        self.sync(&d)?;
        Ok(EditResult { view: d.view(), outcome })
    }

    pub fn undo(&self) -> CmdResult<ProjectView> {
        let mut d = lock(&self.doc)?;
        d.undo();
        self.sync(&d)?;
        Ok(d.view())
    }

    pub fn redo(&self) -> CmdResult<ProjectView> {
        let mut d = lock(&self.doc)?;
        d.redo();
        self.sync(&d)?;
        Ok(d.view())
    }

    pub fn apply_clip_dsp(&self, clips: &[String], fx: &ClipFx) -> CmdResult<FxResult> {
        let mut d = lock(&self.doc)?;
        let note = d.apply_clip_fx(clips, fx)?;
        self.sync(&d)?;
        Ok(FxResult { view: d.view(), note })
    }

    pub fn import_audio(&self, paths: &[PathBuf], track: Option<&str>, pos: u64) -> CmdResult<ImportResult> {
        if paths.is_empty() {
            return Err("Choose at least one audio file.".into());
        }
        let ff = self.ffmpeg();
        let mut d = lock(&self.doc)?;
        let (clips, errors) = d.import(paths, track, pos, ff.as_ref());
        self.sync(&d)?;
        Ok(ImportResult { view: d.view(), clips, errors })
    }

    pub fn export_mixdown(&self, req: &ExportRequest) -> CmdResult<ExportReport> {
        let format = ExportFormat::parse(&req.format).ok_or_else(|| format!("Unknown export format \"{}\".", req.format))?;
        if req.path.trim().is_empty() {
            return Err("Choose where to save the mixdown.".into());
        }
        let mut path = PathBuf::from(req.path.trim());
        if path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()) != Some(format.extension().to_string()) {
            path.set_extension(format.extension());
        }
        let ff = if format.needs_ffmpeg() {
            Some(self.ffmpeg().ok_or_else(|| format!("{} export needs FFmpeg. Install it, or set its path in Settings.", format.label()))?)
        } else {
            None
        };
        if let Some(l) = req.lufs {
            if !(-40.0..=-5.0).contains(&l) {
                return Err("Pick a loudness target between -40 and -5 LUFS.".into());
            }
        }
        if let Some(r) = req.rms_db {
            if !(-60.0..=0.0).contains(&r) {
                return Err("Pick an RMS target between -60 and 0 dB.".into());
            }
        }
        let (project, audio) = {
            let d = lock(&self.doc)?;
            (d.project.clone(), d.audio.clone())
        };
        let dither = match req.dither.as_deref() {
            Some(d) => tekwave_io::Dither::parse(d).ok_or_else(|| format!("Unknown dither \"{d}\"."))?,
            None => tekwave_io::Dither::Tpdf,
        };
        let opts = RenderOptions { start: req.start, end: req.end, lufs: req.lufs, peak_db: req.peak_db.map(|p| p.clamp(-30.0, 0.0)), rms_db: req.rms_db, ceiling_db: req.ceiling_db.map(|c| c.clamp(-30.0, 0.0)), dither };
        let r = render::export_mix(&project, &audio, &path, format, opts, ff.as_ref())?;
        Ok(ExportReport {
            path: path.display().to_string(),
            format: format.id().into(),
            seconds: r.frames as f64 / r.rate.max(1) as f64,
            before: r.before,
            after: r.after,
            gain_db: r.gain_db,
            peak_limited: r.peak_limited,
            skipped: r.skipped,
        })
    }

    /// min/max/rms triples, one per column, for one channel of an asset.
    pub fn waveform_peaks(&self, asset: &str, channel: usize, start: u64, end: u64, columns: usize) -> CmdResult<Vec<f32>> {
        let columns = columns.clamp(1, 16384);
        let d = lock(&self.doc)?;
        let a = d.audio.get(asset).ok_or("That audio is not loaded.")?.clone();
        let pk = d.peaks.get(asset).ok_or("That audio is not loaded.")?.clone();
        drop(d);
        let cols = pk.query(&a, channel, start as usize, end as usize, columns);
        let mut out = Vec::with_capacity(cols.len() * 3);
        for c in cols {
            out.extend_from_slice(&[c.min, c.max, c.rms]);
        }
        Ok(out)
    }

    /// Spectrogram bytes: 8-byte header (columns u32 LE, rows u32 LE), then rows x columns
    /// brightness values, top row = highest frequency.
    pub fn spectrogram(&self, asset: &str, start: u64, end: u64, columns: usize, rows: Option<usize>) -> CmdResult<Vec<u8>> {
        let columns = columns.clamp(1, 4096);
        let a = lock(&self.doc)?.audio.get(asset).ok_or("That audio is not loaded.")?.clone();
        let opts = SpecOptions { rows: rows.unwrap_or(128).clamp(16, 512), ..SpecOptions::default() };
        let end = (end as usize).min(a.frames());
        let start = (start as usize).min(end);
        let t = spectrogram::tile(&a, start, end, columns, opts);
        let mut out = Vec::with_capacity(8 + t.data.len());
        out.extend_from_slice(&(t.columns as u32).to_le_bytes());
        out.extend_from_slice(&(t.rows as u32).to_le_bytes());
        out.extend_from_slice(&t.data);
        Ok(out)
    }

    /// Loudness of the whole mix, or of one clip when given.
    pub fn measure_loudness(&self, clip: Option<&str>) -> CmdResult<Measurement> {
        let d = lock(&self.doc)?;
        match clip {
            Some(cid) => {
                let c = d.project.clip(cid).ok_or("That clip is gone.")?;
                let a = d.audio.get(&c.asset).ok_or("That clip's audio is not loaded.")?;
                let mut part = a.slice(c.src_start as usize, c.len as usize);
                tekwave_dsp::ops::gain(&mut part, c.gain_db);
                Ok(loudness::measure(&part))
            }
            None => {
                let (p, audio) = (d.project.clone(), d.audio.clone());
                drop(d);
                Ok(render::mixdown(&p, &audio, RenderOptions::default())?.1.before)
            }
        }
    }

    /// Open the output device if needed (or if the project's rate changed).
    fn ensure_output(&self, e: &mut Engine, rate: u32) -> CmdResult<()> {
        if e.output_info().is_some() && self.out_rate.load(Ordering::Relaxed) == rate {
            return Ok(());
        }
        let dev = lock(&self.settings)?.output_device.clone();
        let name = if dev.is_empty() { None } else { Some(dev.as_str()) };
        let res = e.open_output(name, rate).or_else(|err| if name.is_some() { e.open_output(None, rate) } else { Err(err) });
        res?;
        self.out_rate.store(rate, Ordering::Relaxed);
        Ok(())
    }

    pub fn play(&self) -> CmdResult<TransportState> {
        {
            let d = lock(&self.doc)?;
            let mut e = lock(&self.engine)?;
            self.ensure_output(&mut e, d.project.sample_rate)?;
            e.set_graph(d.graph());
            e.play();
        }
        self.transport()
    }

    pub fn pause(&self) -> CmdResult<TransportState> {
        lock(&self.engine)?.pause();
        self.transport()
    }

    pub fn stop(&self) -> CmdResult<TransportState> {
        if lock(&self.engine)?.is_recording() {
            self.record_stop()?;
        }
        lock(&self.engine)?.stop();
        self.transport()
    }

    pub fn seek(&self, frame: u64) -> CmdResult<TransportState> {
        lock(&self.engine)?.seek(frame);
        self.transport()
    }

    pub fn set_loop(&self, on: bool, start: u64, end: u64) -> CmdResult<TransportState> {
        lock(&self.engine)?.set_loop(on, start, end);
        self.transport()
    }

    pub fn record_start(&self) -> CmdResult<TransportState> {
        {
            let d = lock(&self.doc)?;
            let input = lock(&self.settings)?.input_device.clone();
            let mut e = lock(&self.engine)?;
            // Playback alongside is optional: record even if no speaker is available.
            if self.ensure_output(&mut e, d.project.sample_rate).is_ok() {
                e.set_graph(d.graph());
            }
            e.start_recording(if input.is_empty() { None } else { Some(input.as_str()) }, &d.dir, 2)?;
        }
        self.transport()
    }

    pub fn record_stop(&self) -> CmdResult<EditResult> {
        let mut d = lock(&self.doc)?;
        let take = lock(&self.engine)?.stop_recording()?;
        if take.frames == 0 {
            let _ = std::fs::remove_file(&take.path);
            return Err("Nothing was recorded (no sound reached TekWave).".into());
        }
        let n = self.takes.fetch_add(1, Ordering::Relaxed) + 1;
        let select = d.add_take(&take, &format!("Take {n}"))?;
        self.sync(&d)?;
        Ok(EditResult { view: d.view(), outcome: Outcome { select: select.clone(), created: select } })
    }

    pub fn transport(&self) -> CmdResult<TransportState> {
        let (rate, length, ids) = {
            let d = lock(&self.doc)?;
            (d.project.sample_rate, d.project.length(), d.project.tracks.iter().map(|t| t.id.clone()).collect::<Vec<_>>())
        };
        let e = lock(&self.engine)?;
        let m = e.meters();
        let sh = &e.shared;
        Ok(TransportState {
            position: e.position(),
            rate,
            length,
            playing: e.is_playing(),
            recording: e.is_recording(),
            recorded_frames: e.recorded_frames(),
            loop_on: sh.loop_on.load(Ordering::Relaxed),
            loop_start: sh.loop_start.load(Ordering::Relaxed),
            loop_end: sh.loop_end.load(Ordering::Relaxed),
            master: Meter { peak: m.out_peak, rms: m.out_rms, clipped: m.out_clipped, lufs_momentary: m.lufs_momentary, lufs_short: m.lufs_short },
            input: Meter { peak: m.in_peak, rms: [0.0; 2], clipped: m.in_clipped, lufs_momentary: None, lufs_short: None },
            output: e.output_info().cloned(),
            gain_reduction: gain_reductions(&ids, &m),
        })
    }

    pub fn get_settings(&self) -> CmdResult<Settings> {
        Ok(lock(&self.settings)?.clone())
    }

    pub fn save_settings(&self, s: Settings) -> CmdResult<Settings> {
        let s = s.normalized();
        s.save(&self.settings_path()).map_err(|e| e.to_string())?;
        let mut cur = lock(&self.settings)?;
        let device_changed = cur.output_device != s.output_device;
        *cur = s.clone();
        drop(cur);
        if device_changed {
            let mut e = lock(&self.engine)?;
            if !e.is_recording() {
                e.close_output();
                self.out_rate.store(0, Ordering::Relaxed);
            }
        }
        Ok(s)
    }

    pub fn check_ffmpeg(&self) -> FfmpegStatus {
        let ff = self.ffmpeg();
        let mut formats: Vec<String> = ExportFormat::ALL.iter().filter(|f| !f.needs_ffmpeg()).map(|f| f.id().to_string()).collect();
        if let Some(f) = &ff {
            formats.extend(f.export_formats().iter().map(|x| x.id().to_string()));
        }
        FfmpegStatus { found: ff.is_some(), path: ff.as_ref().map(|f| f.path.display().to_string()), version: ff.map(|f| f.version), formats }
    }
}

/// Open TekWave's GitHub page, overseer.ae or the FFmpeg download page. Nothing else passes.
pub fn check_link(url: &str) -> CmdResult<&'static str> {
    LINKS.iter().find(|l| **l == url).copied().ok_or_else(|| "TekWave only opens its own GitHub page, overseer.ae and the FFmpeg download page.".to_string())
}

// ---- Tauri commands ----

#[tauri::command]
fn new_project(st: State<AppState>, name: Option<String>, sample_rate: Option<u32>) -> CmdResult<ProjectView> {
    st.new_project(name, sample_rate)
}
#[tauri::command]
fn open_project(st: State<AppState>, path: String) -> CmdResult<ProjectView> {
    st.open_project(Path::new(&path))
}
#[tauri::command]
fn save_project(st: State<AppState>) -> CmdResult<String> {
    st.save_project()
}
#[tauri::command]
fn save_project_as(st: State<AppState>, path: String) -> CmdResult<String> {
    st.save_project_as(Path::new(&path))
}
#[tauri::command]
fn create_demo_project(st: State<AppState>) -> CmdResult<ProjectView> {
    st.create_demo()
}
#[tauri::command]
fn get_project_state(st: State<AppState>) -> CmdResult<ProjectView> {
    st.view()
}
#[tauri::command]
fn apply_edit(st: State<AppState>, edit: Edit) -> CmdResult<EditResult> {
    st.apply_edit(&edit)
}
#[tauri::command]
fn undo(st: State<AppState>) -> CmdResult<ProjectView> {
    st.undo()
}
#[tauri::command]
fn redo(st: State<AppState>) -> CmdResult<ProjectView> {
    st.redo()
}
#[tauri::command]
fn apply_clip_dsp(st: State<AppState>, clips: Vec<String>, fx: ClipFx) -> CmdResult<FxResult> {
    st.apply_clip_dsp(&clips, &fx)
}
#[tauri::command]
fn import_audio(st: State<AppState>, paths: Vec<String>, track: Option<String>, pos: Option<u64>) -> CmdResult<ImportResult> {
    let p: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    st.import_audio(&p, track.as_deref(), pos.unwrap_or(0))
}
#[tauri::command]
async fn export_mixdown(app: AppHandle, request: ExportRequest) -> CmdResult<ExportReport> {
    // Rendering can take a while; keep it off the window's thread.
    tauri::async_runtime::spawn_blocking(move || app.state::<AppState>().export_mixdown(&request)).await.map_err(|e| e.to_string())?
}
#[tauri::command]
fn export_presets() -> Vec<PresetView> {
    export_preset_views()
}
#[tauri::command]
fn get_waveform_peaks(st: State<AppState>, asset: String, channel: usize, start: u64, end: u64, columns: usize) -> CmdResult<Vec<f32>> {
    st.waveform_peaks(&asset, channel, start, end, columns)
}
#[tauri::command]
async fn get_spectrogram(app: AppHandle, asset: String, start: u64, end: u64, columns: usize, rows: Option<usize>) -> CmdResult<Response> {
    let bytes = tauri::async_runtime::spawn_blocking(move || app.state::<AppState>().spectrogram(&asset, start, end, columns, rows)).await.map_err(|e| e.to_string())??;
    Ok(Response::new(bytes))
}
#[tauri::command]
async fn measure_loudness(app: AppHandle, clip: Option<String>) -> CmdResult<Measurement> {
    tauri::async_runtime::spawn_blocking(move || app.state::<AppState>().measure_loudness(clip.as_deref())).await.map_err(|e| e.to_string())?
}
#[tauri::command]
fn list_audio_devices() -> DeviceList {
    tekwave_engine::list_devices()
}
#[tauri::command]
fn transport_play(st: State<AppState>) -> CmdResult<TransportState> {
    st.play()
}
#[tauri::command]
fn transport_pause(st: State<AppState>) -> CmdResult<TransportState> {
    st.pause()
}
#[tauri::command]
fn transport_stop(st: State<AppState>) -> CmdResult<TransportState> {
    st.stop()
}
#[tauri::command]
fn transport_seek(st: State<AppState>, frame: u64) -> CmdResult<TransportState> {
    st.seek(frame)
}
#[tauri::command]
fn transport_set_loop(st: State<AppState>, on: bool, start: u64, end: u64) -> CmdResult<TransportState> {
    st.set_loop(on, start, end)
}
#[tauri::command]
fn record_start(st: State<AppState>) -> CmdResult<TransportState> {
    st.record_start()
}
#[tauri::command]
fn record_stop(st: State<AppState>) -> CmdResult<EditResult> {
    st.record_stop()
}
#[tauri::command]
fn get_transport_state(st: State<AppState>) -> CmdResult<TransportState> {
    st.transport()
}
#[tauri::command]
fn get_settings(st: State<AppState>) -> CmdResult<Settings> {
    st.get_settings()
}
#[tauri::command]
fn save_settings(st: State<AppState>, settings: Settings) -> CmdResult<Settings> {
    st.save_settings(settings)
}
#[tauri::command]
async fn diagnose_summary() -> CmdResult<DiagnoseSummary> {
    let r = tauri::async_runtime::spawn_blocking(diagnose).await.map_err(|e| e.to_string())?;
    let passed = r.checks.iter().filter(|c| c.ok).count();
    Ok(DiagnoseSummary { ok: r.ok, passed, total: r.checks.len(), text: r.to_text() })
}
/// The factory EQ presets (built into the app; all from published standards).
#[tauri::command]
fn eq_presets() -> Vec<tekwave_dsp::presets::PresetInfo> {
    tekwave_dsp::presets::factory()
}
#[tauri::command]
fn check_ffmpeg(st: State<AppState>) -> FfmpegStatus {
    st.check_ffmpeg()
}
#[tauri::command]
fn open_external_url(app: AppHandle, url: String) -> CmdResult<()> {
    let u = check_link(&url)?;
    app.opener().open_url(u, None::<&str>).map_err(|e| format!("Could not open the link: {e}"))
}

/// Windows 11 paints a 1px border round frameless windows in the system accent colour.
/// DWMWA_COLOR_NONE switches it off entirely. Windows 10 ignores the call; there
/// "shadow": false already removes the accent border.
#[cfg(target_os = "windows")]
fn remove_accent_border(win: &tauri::WebviewWindow) {
    use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE};
    if let Ok(h) = win.hwnd() {
        let none: u32 = DWMWA_COLOR_NONE;
        unsafe {
            DwmSetWindowAttribute(h.0 as _, DWMWA_BORDER_COLOR as _, &none as *const u32 as _, std::mem::size_of::<u32>() as u32);
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn remove_accent_border(_win: &tauri::WebviewWindow) {}

fn focus_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app: &AppHandle, _args, _cwd| focus_main(app)))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let data_dir = app.path().app_local_data_dir().unwrap_or_else(|_| std::env::temp_dir().join("TekWave"));
            std::fs::create_dir_all(&data_dir).ok();
            let settings = Settings::load(&data_dir.join("settings.json"));
            app.manage(AppState::new(data_dir, settings)?);
            if let Some(w) = app.get_webview_window("main") {
                remove_accent_border(&w);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            new_project, open_project, save_project, save_project_as, create_demo_project, get_project_state,
            apply_edit, undo, redo, apply_clip_dsp, eq_presets,
            import_audio, export_mixdown, export_presets, get_waveform_peaks, get_spectrogram, measure_loudness,
            list_audio_devices, transport_play, transport_pause, transport_stop, transport_seek, transport_set_loop, record_start, record_stop, get_transport_state,
            get_settings, save_settings, diagnose_summary, check_ffmpeg, open_external_url
        ])
        .run(tauri::generate_context!())
        .expect("error while starting TekWave");
}

#[cfg(test)]
mod tests;
