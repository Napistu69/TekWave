//! The open project and everything that changes it. Kept apart from the Tauri commands so it
//! is tested without a window.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use tekwave_core::audio::AudioBuffer;
use tekwave_core::edit::{Edit, Outcome};
use tekwave_core::history::{History, HistoryState};
use tekwave_core::peaks::Peaks;
use tekwave_core::project::{Curve, Edge, Origin, Project};
use tekwave_core::store;
use tekwave_dsp::loudness::{self, Target};
use tekwave_dsp::mixer::MixGraph;
use tekwave_io::ffmpeg::Ffmpeg;

pub type CmdResult<T> = Result<T, String>;

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SaveKind {
    Folder,
    Zip,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SaveTarget {
    pub path: PathBuf,
    pub kind: SaveKind,
}

/// What the window needs to draw: the whole project plus undo state and file info.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ProjectView {
    pub project: Project,
    pub history: HistoryState,
    pub path: Option<String>,
    pub save_kind: Option<SaveKind>,
    pub length: u64,
    /// Asset ids whose audio is loaded and ready to draw.
    pub loaded: Vec<String>,
    pub problems: Vec<String>,
}

pub struct Doc {
    pub project: Project,
    pub history: History,
    /// The folder holding project.json and audio/ while editing.
    pub dir: PathBuf,
    pub save: Option<SaveTarget>,
    pub audio: HashMap<String, Arc<AudioBuffer>>,
    pub peaks: HashMap<String, Arc<Peaks>>,
    pub problems: Vec<String>,
}

fn stamp() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    format!("{t}-{}", std::process::id())
}

impl Doc {
    /// A new, empty project in a fresh working folder under sessions_dir.
    pub fn new(sessions_dir: &Path, name: &str, rate: u32) -> CmdResult<Doc> {
        let dir = sessions_dir.join(format!("untitled-{}.tekwave", stamp()));
        std::fs::create_dir_all(dir.join(store::AUDIO_DIR)).map_err(|e| format!("Could not create a working folder: {e}"))?;
        let mut project = Project::new(name, rate);
        let mut history = History::new();
        // Start with one track so there is somewhere to drop audio.
        history.apply(&mut project, &Edit::AddTrack { name: Some("Track 1".into()), index: None }).map_err(|e| e.to_string())?;
        history.clear();
        Ok(Doc { project, history, dir, save: None, audio: HashMap::new(), peaks: HashMap::new(), problems: Vec::new() })
    }

    /// Open a folder, project.json or zip (unpacked into sessions_dir).
    pub fn open(path: &Path, sessions_dir: &Path) -> CmdResult<Doc> {
        let zip = store::is_zip(path);
        let unpack = sessions_dir.join(format!("opened-{}.tekwave", stamp()));
        let (project, dir) = store::open(path, &unpack).map_err(|e| e.to_string())?;
        // A zip or folder saves back where it came from; a picked project.json saves to its folder.
        let save_path = if zip || path.is_dir() { path.to_path_buf() } else { dir.clone() };
        let mut d = Doc {
            project,
            history: History::new(),
            dir,
            save: Some(SaveTarget { path: save_path, kind: if zip { SaveKind::Zip } else { SaveKind::Folder } }),
            audio: HashMap::new(),
            peaks: HashMap::new(),
            problems: Vec::new(),
        };
        d.load_all_audio();
        Ok(d)
    }

    pub fn load_all_audio(&mut self) {
        self.problems.clear();
        let ids: Vec<String> = self.project.assets.keys().cloned().collect();
        for id in ids {
            if self.audio.contains_key(&id) {
                continue;
            }
            let a = self.project.assets[&id].clone();
            match tekwave_io::import::load_asset(&self.dir, &a, self.project.sample_rate) {
                Ok(buf) => self.insert_audio(&id, buf),
                Err(e) => self.problems.push(format!("{}: {e}", a.file)),
            }
        }
    }

    fn insert_audio(&mut self, id: &str, buf: AudioBuffer) {
        let pk = Peaks::build(&buf);
        self.peaks.insert(id.to_string(), Arc::new(pk));
        self.audio.insert(id.to_string(), Arc::new(buf));
    }

    pub fn view(&self) -> ProjectView {
        let mut loaded: Vec<String> = self.audio.keys().cloned().collect();
        loaded.sort();
        ProjectView {
            project: self.project.clone(),
            history: self.history.state(),
            path: self.save.as_ref().map(|s| s.path.display().to_string()),
            save_kind: self.save.as_ref().map(|s| s.kind),
            length: self.project.length(),
            loaded,
            problems: self.problems.clone(),
        }
    }

    pub fn graph(&self) -> MixGraph {
        MixGraph::build(&self.project, &self.audio).0
    }

    pub fn edit(&mut self, e: &Edit) -> CmdResult<Outcome> {
        self.history.apply(&mut self.project, e).map_err(|e| e.to_string())
    }

    pub fn undo(&mut self) -> Option<String> {
        self.history.undo(&mut self.project)
    }

    pub fn redo(&mut self) -> Option<String> {
        self.history.redo(&mut self.project)
    }

    /// Save to the current target. Err if there is none yet (the window then asks where).
    pub fn save(&mut self) -> CmdResult<String> {
        let t = self.save.clone().ok_or("Choose where to save this project first.")?;
        self.save_to(&t.path, t.kind)
    }

    pub fn save_to(&mut self, path: &Path, kind: SaveKind) -> CmdResult<String> {
        match kind {
            SaveKind::Folder => {
                if path.is_file() {
                    return Err(format!("{} is a file; choose a folder name for the project.", path.display()));
                }
                store::save_folder(&self.project, &self.dir, path).map_err(|e| e.to_string())?;
                // From now on edit inside the saved folder, so new audio lands there.
                self.dir = path.to_path_buf();
            }
            SaveKind::Zip => {
                store::save_zip(&self.project, &self.dir, path).map_err(|e| e.to_string())?;
            }
        }
        self.save = Some(SaveTarget { path: path.to_path_buf(), kind });
        self.history.mark_saved();
        Ok(path.display().to_string())
    }

    /// Import files. Each lands on its own new track (or on track when given) at pos.
    /// The whole import is one undo step. Returns (new clip ids, per-file errors).
    pub fn import(&mut self, paths: &[PathBuf], track: Option<&str>, pos: u64, ff: Option<&Ffmpeg>) -> (Vec<String>, Vec<String>) {
        let mut after = self.project.clone();
        let mut errors = Vec::new();
        let mut made = Vec::new();
        let mut staged: Vec<(String, AudioBuffer)> = Vec::new();
        for p in paths {
            let im = match tekwave_io::import::import_file(&self.dir, p, after.sample_rate, ff) {
                Ok(im) => im,
                Err(e) => {
                    errors.push(e);
                    continue;
                }
            };
            let res = (|| -> CmdResult<String> {
                // The same file imported twice shares one asset.
                let id = match after.assets.iter().find(|(_, a)| a.file == im.asset.file).map(|(id, _)| id.clone()) {
                    Some(id) => id,
                    None => {
                        let id = after.fresh_id("a");
                        Edit::AddAsset { id: id.clone(), asset: im.asset.clone() }.apply(&mut after).map_err(|e| e.to_string())?;
                        id
                    }
                };
                let t = match track {
                    Some(t) => t.to_string(),
                    None => Edit::AddTrack { name: Some(trim_ext(&im.asset.origin.name)), index: None }.apply(&mut after).map_err(|e| e.to_string())?.created[0].clone(),
                };
                let o = Edit::AddClip { track: t, asset: id.clone(), pos, src_start: 0, len: None, name: None }.apply(&mut after).map_err(|e| e.to_string())?;
                Ok(o.select.into_iter().next().unwrap_or_default() + "|" + &id)
            })();
            match res {
                Ok(s) => {
                    let (clip, id) = s.split_once('|').unwrap_or_default();
                    made.push(clip.to_string());
                    staged.push((id.to_string(), im.audio));
                }
                Err(e) => errors.push(e),
            }
        }
        for (id, buf) in staged {
            if !self.audio.contains_key(&id) {
                self.insert_audio(&id, buf);
            }
        }
        if !made.is_empty() {
            self.commit(after, "Import audio");
        }
        (made, errors)
    }

    /// Put a changed copy of the project in place as one undo step.
    pub fn commit(&mut self, after: Project, label: &str) {
        let before = std::mem::replace(&mut self.project, after);
        if before != self.project {
            self.history.push_step(before, label);
        }
    }

    /// Bring a finished recording in as a clip on the armed track (or a new one).
    pub fn add_take(&mut self, take: &tekwave_engine::record::FinishedTake, name: &str) -> CmdResult<Vec<String>> {
        let im = tekwave_io::import::commit_take(&self.dir, &take.path, name)?;
        let rate = self.project.sample_rate;
        let (asset, audio) = if im.audio.rate != rate {
            let a = tekwave_io::conform(&im.audio, rate)?;
            let asset = tekwave_io::import::write_asset(&self.dir, &a, Origin { kind: "recording".into(), name: name.into() })?;
            (asset, a)
        } else {
            (im.asset, im.audio)
        };
        let id = self.project.fresh_id("a");
        let pos = take.start_pos;
        let mut after = self.project.clone();
        Edit::AddAsset { id: id.clone(), asset }.apply(&mut after).map_err(|e| e.to_string())?;
        let track = match after.tracks.iter().find(|t| t.arm).map(|t| t.id.clone()) {
            Some(t) => t,
            None => Edit::AddTrack { name: Some(name.into()), index: None }.apply(&mut after).map_err(|e| e.to_string())?.created[0].clone(),
        };
        let o = Edit::AddClip { track, asset: id.clone(), pos, src_start: 0, len: None, name: Some(name.into()) }.apply(&mut after).map_err(|e| e.to_string())?;
        self.insert_audio(&id, audio);
        self.commit(after, "Record");
        Ok(o.select)
    }

    /// Process selected clips into new audio files (the originals stay) and point the clips at them.
    /// The mono sum of one track's clips (with clip gain) over [start, start + len) frames.
    fn control_signal(&self, p: &Project, track: &str, start: u64, len: usize) -> Vec<f32> {
        let mut out = vec![0f32; len];
        for k in p.clips.iter().filter(|k| k.track == track) {
            let Some(a) = self.audio.get(&k.asset) else { continue };
            let (from, to) = (k.pos.max(start), k.end().min(start + len as u64));
            let g = tekwave_core::audio::db_to_gain(k.gain_db) / a.channels.max(1) as f32;
            for t in from..to {
                let f = (k.src_start + t - k.pos) as usize;
                if f < a.frames() {
                    let s: f32 = (0..a.channels as usize).map(|ch| a.sample(f, ch)).sum();
                    out[(t - start) as usize] += s * g;
                }
            }
        }
        out
    }

    pub fn apply_clip_fx(&mut self, clips: &[String], fx: &ClipFx) -> CmdResult<String> {
        if clips.is_empty() {
            return Err("Select a clip first.".into());
        }
        let mut after = self.project.clone();
        let mut new_audio = Vec::new();
        let mut notes = Vec::new();
        // (track, original end of the clip, frames removed) for rippling later clips up.
        let mut ripples: Vec<(String, u64, i64)> = Vec::new();
        for cid in clips {
            let c = after.clip(cid).ok_or("One of the selected clips is gone.")?.clone();
            let src = self.audio.get(&c.asset).ok_or("That clip's audio is not loaded.")?;
            let mut part = src.slice(c.src_start as usize, c.len as usize);
            let label = match fx {
                ClipFx::Reverse => {
                    tekwave_dsp::ops::reverse(&mut part);
                    "reverse".to_string()
                }
                ClipFx::Silence { start, end } => {
                    let (s, e) = match (start, end) {
                        (Some(s), Some(e)) if e > s => (s.saturating_sub(c.pos).min(c.len), e.saturating_sub(c.pos).min(c.len)),
                        _ => (0, c.len),
                    };
                    if e <= s {
                        continue;
                    }
                    tekwave_dsp::ops::silence(&mut part, s as usize, e as usize);
                    "silence".to_string()
                }
                ClipFx::Gain { db } => {
                    tekwave_dsp::ops::gain(&mut part, *db);
                    format!("gain {db:+.1} dB")
                }
                ClipFx::NormalizePeak { db } => match tekwave_dsp::ops::peak_normalize(&mut part, *db) {
                    Some(_) => format!("peak normalize {db:.1} dBFS"),
                    None => {
                        notes.push(format!("{} is silent", c.name));
                        continue;
                    }
                },
                ClipFx::NormalizeLufs { lufs } => match loudness::normalize(&mut part, Target::Lufs { lufs: *lufs, ceiling_db: Some(-1.0) }) {
                    Some(r) => {
                        if r.peak_limited {
                            notes.push(format!("{} was held back by the -1 dBTP peak ceiling", c.name));
                        }
                        format!("loudness {lufs:.0} LUFS")
                    }
                    None => {
                        notes.push(format!("{} is too quiet to measure", c.name));
                        continue;
                    }
                },
                ClipFx::NormalizeRms { db } => match loudness::normalize(&mut part, Target::Rms { db: *db, ceiling_db: Some(-1.0) }) {
                    Some(r) => {
                        if r.peak_limited {
                            notes.push(format!("{} was held back by the -1 dBTP peak ceiling", c.name));
                        }
                        format!("RMS {db:.0} dB")
                    }
                    None => {
                        notes.push(format!("{} is silent", c.name));
                        continue;
                    }
                },
                ClipFx::Fade { edge, len, curve } => {
                    let n = (*len).min(c.len) as usize;
                    if n == 0 {
                        continue;
                    }
                    tekwave_dsp::ops::bake_fade(&mut part, *edge, n, *curve);
                    format!("fade {}", if *edge == Edge::In { "in" } else { "out" })
                }
                ClipFx::RemoveDc => {
                    tekwave_dsp::ops::remove_dc(&mut part);
                    "DC removed".to_string()
                }
                ClipFx::Invert => {
                    tekwave_dsp::ops::invert(&mut part);
                    "inverted".to_string()
                }
                ClipFx::AutoDuck { control_track, duck_db, threshold_db, fade_down_ms, fade_up_ms, min_pause_ms } => {
                    if *control_track == c.track {
                        return Err("Pick a different track as the voice to duck under.".into());
                    }
                    let control = self.control_signal(&after, control_track, c.pos, c.len as usize);
                    let d = tekwave_dsp::duck::Duck {
                        duck_db: *duck_db,
                        threshold_db: *threshold_db,
                        fade_down_ms: *fade_down_ms,
                        fade_up_ms: *fade_up_ms,
                        min_pause_ms: *min_pause_ms,
                    };
                    if tekwave_dsp::duck::auto_duck(&mut part, &control, &d) == 0 {
                        notes.push(format!("{} has no talking under it to duck", c.name));
                        continue;
                    }
                    format!("ducked {duck_db:.0} dB")
                }
                ClipFx::TruncateSilence { threshold_db, min_ms, keep_ms, ripple } => {
                    let removed = tekwave_dsp::ops::truncate_silence(&mut part, *threshold_db, *min_ms, *keep_ms);
                    if removed == 0 {
                        notes.push(format!("{} has no pause long enough to shorten", c.name));
                        continue;
                    }
                    if *ripple {
                        ripples.push((c.track.clone(), c.pos + c.len, -(removed as i64)));
                    }
                    notes.push(format!("{} is {:.1} s shorter", c.name, removed as f64 / part.rate as f64));
                    "pauses shortened".to_string()
                }
                ClipFx::Stretch { tempo, semitones, ripple } => {
                    part = tekwave_dsp::stretch::change(&part, *tempo, *semitones);
                    let delta = part.frames() as i64 - c.len as i64;
                    if *ripple && delta != 0 {
                        ripples.push((c.track.clone(), c.pos + c.len, delta));
                    }
                    format!("speed {:.0}%, pitch {semitones:+.1} st", tempo * 100.0)
                }
                ClipFx::Denoise { mix } => {
                    part = tekwave_dsp::denoise::denoise(&part, *mix)?;
                    "noise reduced".to_string()
                }
                ClipFx::Eq { params } => {
                    let mut f = tekwave_dsp::eq::Eq3Filter::new(part.rate, *params);
                    let ch = part.channels as usize;
                    f.process_buffer(&mut part.samples, ch);
                    "EQ".to_string()
                }
            };
            let asset = tekwave_io::import::write_asset(&self.dir, &part, Origin { kind: "effect".into(), name: format!("{} ({label})", c.name) })?;
            let id = after.fresh_id("a");
            let frames = asset.frames;
            Edit::AddAsset { id: id.clone(), asset }.apply(&mut after).map_err(|e| e.to_string())?;
            Edit::ReplaceClipAudio { clip: cid.clone(), asset: id.clone(), src_start: 0, len: frames }.apply(&mut after).map_err(|e| e.to_string())?;
            new_audio.push((id, part));
        }
        if new_audio.is_empty() {
            return Err(if notes.is_empty() { "Nothing to change.".into() } else { notes.join("; ") });
        }
        // Ripple: clips that started at or after a changed clip's old end, on the same track,
        // move by the change in length (up when shorter, so no gap is left; later when longer, so
        // nothing overlaps). Latest first, so earlier ends stay valid.
        ripples.sort_by_key(|r| std::cmp::Reverse(r.1));
        for (track, end, delta) in ripples {
            let later: Vec<String> = after.clips.iter().filter(|k| k.track == track && k.pos >= end).map(|k| k.id.clone()).collect();
            if !later.is_empty() {
                Edit::MoveClips { clips: later, delta, track_offset: 0 }.apply(&mut after).map_err(|e| e.to_string())?;
            }
        }
        for (id, a) in new_audio {
            self.insert_audio(&id, a);
        }
        self.commit(after, fx.label());
        Ok(notes.join("; "))
    }
}

#[derive(serde::Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ClipFx {
    Reverse,
    Silence { #[serde(default)] start: Option<u64>, #[serde(default)] end: Option<u64> },
    Gain { db: f32 },
    NormalizePeak { db: f32 },
    NormalizeLufs { lufs: f64 },
    /// Plain RMS level (dBFS) with a -1 dBTP ceiling.
    NormalizeRms { db: f64 },
    Eq { params: tekwave_core::project::Eq3 },
    /// Bake a fade into the audio (the timeline's fade handles stay non-destructive).
    Fade { edge: Edge, len: u64, #[serde(default)] curve: Curve },
    RemoveDc,
    Invert,
    /// Shorten pauses quieter than threshold_db and longer than min_ms down to keep_ms.
    /// With ripple (the default), later clips on the same track move up to close the gap.
    TruncateSilence { threshold_db: f32, min_ms: f32, keep_ms: f32, #[serde(default = "yes")] ripple: bool },
    /// Speech noise reduction (RNNoise); mix 0 to 1.
    Denoise { mix: f32 },
    /// Change speed (tempo 2 = twice as fast) and pitch (semitones) independently.
    /// With ripple (the default), later clips on the track move with the new end.
    Stretch { tempo: f64, semitones: f32, #[serde(default = "yes")] ripple: bool },
    /// Lower the selected clips wherever control_track (a voice) is talking.
    AutoDuck {
        control_track: String,
        duck_db: f32,
        threshold_db: f32,
        fade_down_ms: f32,
        fade_up_ms: f32,
        min_pause_ms: f32,
    },
}

fn yes() -> bool {
    true
}

impl ClipFx {
    pub fn label(&self) -> &'static str {
        match self {
            ClipFx::Reverse => "Reverse",
            ClipFx::Silence { .. } => "Silence",
            ClipFx::Gain { .. } => "Apply gain",
            ClipFx::NormalizePeak { .. } => "Peak normalize",
            ClipFx::NormalizeLufs { .. } => "Loudness normalize",
            ClipFx::NormalizeRms { .. } => "RMS normalize",
            ClipFx::Eq { .. } => "Apply EQ",
            ClipFx::Fade { .. } => "Bake fade",
            ClipFx::RemoveDc => "Remove DC",
            ClipFx::Invert => "Invert",
            ClipFx::TruncateSilence { .. } => "Truncate silence",
            ClipFx::Denoise { .. } => "Reduce noise",
            ClipFx::Stretch { .. } => "Change speed and pitch",
            ClipFx::AutoDuck { .. } => "Auto duck",
        }
    }
}

fn trim_ext(name: &str) -> String {
    let n = match name.rfind('.') {
        Some(i) if i > 0 => &name[..i],
        _ => name,
    };
    n.chars().take(40).collect()
}
