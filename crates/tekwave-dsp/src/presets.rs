//! EQ preset files (.tekeq.json, "tekwave-eq-preset" version 1): the factory library built into
//! the app, and a loader for files that never panics and clamps every value.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tekwave_core::fx::{EqBand, ParamEq};

pub const FORMAT: &str = "tekwave-eq-preset";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct PresetOrigin {
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub standard: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub source: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PresetFile {
    pub format: String,
    pub version: u32,
    pub name: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub origin: PresetOrigin,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub bands: Vec<EqBand>,
    #[serde(default)]
    pub output_gain_db: f64,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(flatten)]
    pub unknown: Map<String, Value>,
}

/// What the window gets: the file name, words for the menu, and ready-to-use EQ settings.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct PresetInfo {
    pub file: String,
    pub name: String,
    pub note: String,
    pub source: String,
    pub params: ParamEq,
}

/// Read a preset file. Unknown keys are kept; values are clamped; anything else is a plain error.
pub fn parse(text: &str) -> Result<PresetFile, String> {
    let mut p: PresetFile = serde_json::from_str(text).map_err(|e| format!("This is not a readable EQ preset ({e})."))?;
    if p.format != FORMAT {
        return Err(format!("This is not a TekWave EQ preset (format is \"{}\").", p.format));
    }
    if p.version != 1 {
        return Err(format!("This preset was saved by a newer TekWave (preset version {}).", p.version));
    }
    if !p.kind.is_empty() && p.kind != "param_eq" {
        return Err(format!("TekWave cannot load \"{}\" presets yet.", p.kind));
    }
    let eq = ParamEq { bands: p.bands, output_gain_db: p.output_gain_db }.clamped();
    p.bands = eq.bands;
    p.output_gain_db = eq.output_gain_db;
    p.name = p.name.trim().chars().take(80).collect();
    if p.name.is_empty() {
        p.name = "Untitled preset".into();
    }
    Ok(p)
}

impl PresetFile {
    pub fn params(&self) -> ParamEq {
        ParamEq { bands: self.bands.clone(), output_gain_db: self.output_gain_db }
    }
}

macro_rules! factory_files {
    ($($f:literal),* $(,)?) => { [$(($f, include_str!(concat!("../presets/eq/", $f)))),*] };
}

/// The built-in presets (all from published standards; see presets/eq/README.md).
pub const FACTORY: [(&str, &str); 7] = factory_files![
    "riaa-playback.tekeq.json",
    "fm-deemphasis-50us.tekeq.json",
    "fm-deemphasis-75us.tekeq.json",
    "cd-deemphasis-50-15us.tekeq.json",
    "tape-nab-3180-50us.tekeq.json",
    "tape-cassette-type1-3180-120us.tekeq.json",
    "tape-cassette-type2-3180-70us.tekeq.json",
];

pub fn factory() -> Vec<PresetInfo> {
    FACTORY
        .iter()
        .filter_map(|(file, text)| parse(text).ok().map(|p| PresetInfo { file: (*file).into(), name: p.name.clone(), note: p.origin.note.clone(), source: p.origin.source.clone(), params: p.params() }))
        .collect()
}
