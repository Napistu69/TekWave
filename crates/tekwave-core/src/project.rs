//! project.json v2: the whole edit as plain, human-readable JSON.
//! v2 adds an insert chain (track.inserts, master.inserts) in place of v1's one-EQ-per-track
//! `effects` list; v1 files are upgraded on load (migrate_v1) and nothing is lost.
//!
//! Every time and length is a whole number of samples at the project sample rate, so saving
//! and loading never drifts. Audio lives next to it as ordinary WAV/FLAC files in audio/.
//! Fields this version does not know are kept and written back untouched.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::{invalid, Result};
use crate::fx::{BandType, Builtin, EqBand, Insert, ParamEq, MAX_INSERTS};

pub const FORMAT: &str = "tekwave-project";
pub const SCHEMA_VERSION: u32 = 2;
pub const SAMPLE_RATES: [u32; 6] = [22050, 32000, 44100, 48000, 88200, 96000];
pub const MASTER: &str = "master";

/// Colours offered for new tracks (cycled), from the Ember palette.
pub const TRACK_COLORS: [&str; 8] = ["#E5573B", "#D9A441", "#4FB3A9", "#7C8CF2", "#C46BD6", "#6FBF5B", "#E08A3C", "#5AA6E0"];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Project {
    pub format: String,
    pub version: u32,
    #[serde(default)]
    pub created_by: String,
    pub name: String,
    pub sample_rate: u32,
    #[serde(default)]
    pub assets: BTreeMap<String, Asset>,
    #[serde(default)]
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub clips: Vec<Clip>,
    #[serde(default)]
    pub fades: Vec<Fade>,
    #[serde(default)]
    pub markers: Vec<Marker>,
    #[serde(default)]
    pub master: Master,
    /// Counter for fresh ids ("t3", "c17", ...), so ids are never reused.
    #[serde(default)]
    pub next_id: u64,
    /// Anything a newer TekWave wrote that this one does not understand.
    #[serde(flatten)]
    pub unknown: Map<String, Value>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Asset {
    /// Path inside the project folder, always with forward slashes, e.g. "audio/3f9c1a2b.wav".
    pub file: String,
    /// BLAKE3 hash of the file's bytes (hex), so a damaged or swapped file is noticed.
    #[serde(default)]
    pub hash: String,
    pub rate: u32,
    pub channels: u16,
    pub frames: u64,
    #[serde(default)]
    pub origin: Origin,
    #[serde(flatten)]
    pub unknown: Map<String, Value>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Origin {
    /// "import", "recording" or "effect".
    #[serde(default)]
    pub kind: String,
    /// The original file name (import), the take name (recording) or the effect applied.
    #[serde(default)]
    pub name: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TrackView {
    #[default]
    Wave,
    Spectrogram,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Track {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub gain_db: f32,
    /// -1 (left) to +1 (right).
    #[serde(default)]
    pub pan: f32,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub solo: bool,
    /// Armed tracks receive the next recording.
    #[serde(default)]
    pub arm: bool,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub view: TrackView,
    /// Processors in playing order.
    #[serde(default)]
    pub inserts: Vec<Insert>,
    #[serde(flatten)]
    pub unknown: Map<String, Value>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Clip {
    pub id: String,
    pub track: String,
    pub asset: String,
    /// Where the clip starts on the timeline.
    pub pos: u64,
    /// Where in the asset the clip starts (trimming the left edge moves this, nothing is cut).
    #[serde(default)]
    pub src_start: u64,
    pub len: u64,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub name: String,
    #[serde(flatten)]
    pub unknown: Map<String, Value>,
}

impl Clip {
    pub fn end(&self) -> u64 {
        self.pos + self.len
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    In,
    Out,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Curve {
    Linear,
    #[default]
    EqualPower,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Fade {
    pub clip: String,
    pub edge: Edge,
    pub len: u64,
    #[serde(default)]
    pub curve: Curve,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum EffectKind {
    #[default]
    Eq3,
}

/// v0.1's 3-band EQ (low shelf, peaking mid, high shelf). Still used by the destructive clip EQ;
/// in projects it becomes a 3-band parametric EQ insert (see Eq3::to_param_eq).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct Eq3 {
    pub low_freq: f32,
    pub low_gain_db: f32,
    pub mid_freq: f32,
    pub mid_gain_db: f32,
    pub mid_q: f32,
    pub high_freq: f32,
    pub high_gain_db: f32,
}

impl Default for Eq3 {
    fn default() -> Self {
        Eq3 { low_freq: 120.0, low_gain_db: 0.0, mid_freq: 1000.0, mid_gain_db: 0.0, mid_q: 0.9, high_freq: 8000.0, high_gain_db: 0.0 }
    }
}

impl Eq3 {
    pub fn is_flat(&self) -> bool {
        self.low_gain_db == 0.0 && self.mid_gain_db == 0.0 && self.high_gain_db == 0.0
    }
    pub fn clamped(self) -> Eq3 {
        let f = |v: f32, lo: f32, hi: f32, d: f32| if v.is_finite() { v.clamp(lo, hi) } else { d };
        let d = Eq3::default();
        Eq3 {
            low_freq: f(self.low_freq, 20.0, 1000.0, d.low_freq),
            low_gain_db: f(self.low_gain_db, -24.0, 24.0, 0.0),
            mid_freq: f(self.mid_freq, 100.0, 10000.0, d.mid_freq),
            mid_gain_db: f(self.mid_gain_db, -24.0, 24.0, 0.0),
            mid_q: f(self.mid_q, 0.1, 10.0, d.mid_q),
            high_freq: f(self.high_freq, 1000.0, 20000.0, d.high_freq),
            high_gain_db: f(self.high_gain_db, -24.0, 24.0, 0.0),
        }
    }
}

impl Eq3 {
    /// The same curve as a parametric EQ: identical biquads (shelves use slope 1, as v0.1 did).
    pub fn to_param_eq(&self) -> ParamEq {
        let p = self.clamped();
        let b = |kind, freq: f32, gain: f32, q: f64| EqBand { kind, freq: freq as f64, gain_db: gain as f64, q, slope: 1.0, ..EqBand::default() };
        ParamEq {
            bands: vec![
                b(BandType::LowShelf, p.low_freq, p.low_gain_db, 0.707),
                b(BandType::Peaking, p.mid_freq, p.mid_gain_db, p.mid_q as f64),
                b(BandType::HighShelf, p.high_freq, p.high_gain_db, 0.707),
            ],
            output_gain_db: 0.0,
        }
    }
}

/// A v0.1 project.json effect entry (only read while upgrading a v1 file).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Effect {
    pub id: String,
    /// A track id, or "master".
    pub target: String,
    #[serde(default)]
    pub kind: EffectKind,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub params: Eq3,
}

fn yes() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Marker {
    pub id: String,
    pub pos: u64,
    #[serde(default)]
    pub text: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Master {
    #[serde(default)]
    pub gain_db: f32,
    /// Processors in playing order, after the tracks are summed and master gain is applied
    /// (so a limiter here is the last thing that touches the level).
    #[serde(default)]
    pub inserts: Vec<Insert>,
    #[serde(flatten)]
    pub unknown: Map<String, Value>,
}

impl Project {
    pub fn new(name: &str, sample_rate: u32) -> Project {
        Project {
            format: FORMAT.into(),
            version: SCHEMA_VERSION,
            created_by: format!("TekWave {}", crate::VERSION),
            name: name.into(),
            sample_rate,
            assets: BTreeMap::new(),
            tracks: Vec::new(),
            clips: Vec::new(),
            fades: Vec::new(),
            markers: Vec::new(),
            master: Master::default(),
            next_id: 1,
            unknown: Map::new(),
        }
    }

    pub fn from_json(text: &str) -> Result<Project> {
        let mut v: Value = serde_json::from_str(text)?;
        if v.get("version").and_then(Value::as_u64) == Some(1) {
            migrate_v1(&mut v)?;
        }
        let p: Project = serde_json::from_value(v)?;
        p.validate()?;
        Ok(p)
    }

    pub fn to_json(&self) -> Result<String> {
        let mut s = serde_json::to_string_pretty(self)?;
        s.push('\n');
        Ok(s)
    }

    pub fn fresh_id(&mut self, prefix: &str) -> String {
        loop {
            let id = format!("{prefix}{}", self.next_id.max(1));
            self.next_id = self.next_id.max(1) + 1;
            let taken = self.tracks.iter().any(|t| t.id == id)
                || self.clips.iter().any(|c| c.id == id)
                || self.markers.iter().any(|m| m.id == id)
                || self.all_inserts().any(|i| i.id == id)
                || self.assets.contains_key(&id);
            if !taken {
                return id;
            }
        }
    }

    pub fn track(&self, id: &str) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }
    pub fn track_index(&self, id: &str) -> Option<usize> {
        self.tracks.iter().position(|t| t.id == id)
    }
    pub fn clip(&self, id: &str) -> Option<&Clip> {
        self.clips.iter().find(|c| c.id == id)
    }
    pub fn clip_mut(&mut self, id: &str) -> Option<&mut Clip> {
        self.clips.iter_mut().find(|c| c.id == id)
    }

    /// The fade on one edge of a clip, if any (length 0 means none).
    pub fn fade(&self, clip: &str, edge: Edge) -> Option<&Fade> {
        self.fades.iter().find(|f| f.clip == clip && f.edge == edge && f.len > 0)
    }

    /// The insert chain of a track id or "master".
    pub fn inserts(&self, target: &str) -> Option<&Vec<Insert>> {
        if target == MASTER { Some(&self.master.inserts) } else { self.track(target).map(|t| &t.inserts) }
    }
    pub fn inserts_mut(&mut self, target: &str) -> Option<&mut Vec<Insert>> {
        if target == MASTER { Some(&mut self.master.inserts) } else { self.tracks.iter_mut().find(|t| t.id == target).map(|t| &mut t.inserts) }
    }
    /// Every insert in the project (tracks first, then master).
    pub fn all_inserts(&self) -> impl Iterator<Item = &Insert> {
        self.tracks.iter().flat_map(|t| t.inserts.iter()).chain(self.master.inserts.iter())
    }

    /// The end of the last clip, in samples.
    pub fn length(&self) -> u64 {
        self.clips.iter().map(|c| c.end()).max().unwrap_or(0)
    }

    pub fn any_solo(&self) -> bool {
        self.tracks.iter().any(|t| t.solo)
    }

    /// Whether a track is heard right now (mute and solo rules).
    pub fn audible(&self, t: &Track) -> bool {
        !t.mute && (!self.any_solo() || t.solo)
    }

    /// Check every reference and number, so a hand-edited file fails clearly instead of oddly.
    pub fn validate(&self) -> Result<()> {
        if self.format != FORMAT {
            return invalid(format!("This is not a TekWave project (format is \"{}\").", self.format));
        }
        if self.version == 0 || self.version > SCHEMA_VERSION {
            return invalid(format!("This project was saved by a newer TekWave (project version {}). Please update TekWave.", self.version));
        }
        if !(8000..=384000).contains(&self.sample_rate) {
            return invalid(format!("Unsupported sample rate {} Hz.", self.sample_rate));
        }
        let mut ids = std::collections::HashSet::new();
        for t in &self.tracks {
            if !ids.insert(t.id.as_str()) {
                return invalid(format!("Two tracks share the id {}.", t.id));
            }
        }
        for (id, a) in &self.assets {
            if !safe_relative(&a.file) {
                return invalid(format!("Asset {id} points outside the project folder ({}).", a.file));
            }
            if a.channels == 0 {
                return invalid(format!("Asset {id} has no channels."));
            }
        }
        let mut clip_ids = std::collections::HashSet::new();
        for c in &self.clips {
            if !clip_ids.insert(c.id.as_str()) {
                return invalid(format!("Two clips share the id {}.", c.id));
            }
            if self.track(&c.track).is_none() {
                return invalid(format!("Clip {} is on a track that does not exist ({}).", c.id, c.track));
            }
            let Some(a) = self.assets.get(&c.asset) else {
                return invalid(format!("Clip {} uses audio that is not listed ({}).", c.id, c.asset));
            };
            if c.len == 0 || c.src_start + c.len > a.frames {
                return invalid(format!("Clip {} reaches past the end of its audio.", c.id));
            }
        }
        for f in &self.fades {
            if self.clip(&f.clip).is_none() {
                return invalid(format!("A fade belongs to a clip that does not exist ({}).", f.clip));
            }
        }
        let mut insert_ids = std::collections::HashSet::new();
        for t in self.tracks.iter().map(|t| (&t.name, &t.inserts)).chain(std::iter::once((&"Master".to_string(), &self.master.inserts))) {
            if t.1.len() > MAX_INSERTS {
                return invalid(format!("{} has more than {MAX_INSERTS} effects.", t.0));
            }
            for i in t.1 {
                if i.id.is_empty() || !insert_ids.insert(i.id.as_str()) {
                    return invalid(format!("Two effects share the id {}.", i.id));
                }
                if i.kind.trim().is_empty() {
                    return invalid(format!("Effect {} has no kind.", i.id));
                }
                if Builtin::parse(&i.kind, &i.params).is_err() {
                    return invalid(format!("Effect {} ({}) has settings TekWave cannot read.", i.id, i.kind));
                }
            }
        }
        Ok(())
    }
}

/// Upgrade a v1 project.json (as JSON) to v2 in place: each v1 effect (one 3-band EQ per track or
/// master) becomes a parametric EQ insert with the same id, curve and on/off state. Entries that
/// cannot be read are kept under "v1_effects_unread" so nothing is thrown away.
pub fn migrate_v1(v: &mut Value) -> Result<()> {
    let Some(obj) = v.as_object_mut() else { return invalid("project.json is not a JSON object.") };
    let effects = match obj.remove("effects") {
        Some(Value::Array(a)) => a,
        Some(Value::Null) | None => Vec::new(),
        Some(other) => vec![other],
    };
    let mut unread = Vec::new();
    for e in effects {
        let Ok(fx) = serde_json::from_value::<Effect>(e.clone()) else {
            unread.push(e);
            continue;
        };
        let b = Builtin::ParamEq(fx.params.to_param_eq());
        let mut ins = Insert::new(fx.id.clone(), &b);
        ins.enabled = fx.enabled;
        let ins = serde_json::to_value(ins)?;
        let target: Option<&mut Value> = if fx.target == MASTER {
            let m = obj.entry("master").or_insert_with(|| Value::Object(Map::new()));
            if !m.is_object() {
                *m = Value::Object(Map::new());
            }
            Some(m)
        } else {
            obj.get_mut("tracks").and_then(Value::as_array_mut).and_then(|ts| ts.iter_mut().find(|t| t.get("id").and_then(Value::as_str) == Some(fx.target.as_str())))
        };
        match target.and_then(Value::as_object_mut) {
            Some(t) => match t.entry("inserts").or_insert_with(|| Value::Array(Vec::new())) {
                Value::Array(list) => list.push(ins),
                _ => unread.push(e),
            },
            None => unread.push(e),
        }
    }
    if !unread.is_empty() {
        obj.insert("v1_effects_unread".into(), Value::Array(unread));
    }
    obj.insert("version".into(), Value::from(SCHEMA_VERSION));
    Ok(())
}

/// A relative path that stays inside the project folder.
pub fn safe_relative(p: &str) -> bool {
    !p.is_empty()
        && !p.starts_with('/')
        && !p.starts_with('\\')
        && !p.contains(':')
        && p.split(['/', '\\']).all(|seg| !seg.is_empty() && seg != ".." && seg != ".")
}
