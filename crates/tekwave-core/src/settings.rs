//! App preferences, saved as settings.json in the user's local app-data folder.
use std::path::Path;

use serde::{Deserialize, Serialize};

pub const FONTS: [&str; 6] = ["Segoe UI", "Inter", "Calibri", "Verdana", "Atkinson Hyperlegible", "System"];
pub const MIN_FONT: u32 = 11;
pub const MAX_FONT: u32 = 24;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct CustomColors {
    pub text: Option<String>,
    pub accent: Option<String>,
    pub background: Option<String>,
    pub button: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// "ember" (default), "jungle" or "custom".
    pub theme: String,
    pub custom: CustomColors,
    pub font_family: String,
    pub font_size: u32,
    pub default_sample_rate: u32,
    pub ripple_default: bool,
    /// Shorten pauses and speed changes move later clips on the track with the clip's new end
    /// (the "Close the gap" box). On by default.
    pub close_gaps: bool,
    pub snap: bool,
    /// Full path to ffmpeg(.exe); empty = look next to TekWave and on PATH.
    pub ffmpeg_path: String,
    /// Off by default. When on, About shows a button that opens the releases page in your
    /// browser. TekWave itself never connects to anything.
    pub update_check: bool,
    pub input_device: String,
    pub output_device: String,
    pub remember_recent: bool,
    pub recent: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: "ember".into(),
            custom: CustomColors::default(),
            font_family: "Segoe UI".into(),
            font_size: 14,
            default_sample_rate: 48000,
            ripple_default: false,
            close_gaps: true,
            snap: true,
            ffmpeg_path: String::new(),
            update_check: false,
            input_device: String::new(),
            output_device: String::new(),
            remember_recent: true,
            recent: Vec::new(),
        }
    }
}

fn hex_or_none(v: &Option<String>) -> Option<String> {
    v.as_ref().filter(|s| s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())).map(|s| s.to_ascii_lowercase())
}

impl Settings {
    /// Repair anything out of range (hand edits, older versions). Accepts old theme labels.
    pub fn normalized(mut self) -> Settings {
        let d = Settings::default();
        let t = self.theme.trim().to_ascii_lowercase();
        self.theme = match t.as_str() {
            "ember" | "tektribe ember" => "ember".into(),
            "jungle" => "jungle".into(),
            "custom" => "custom".into(),
            _ => d.theme.clone(),
        };
        if !FONTS.contains(&self.font_family.as_str()) {
            self.font_family = d.font_family.clone();
        }
        self.font_size = self.font_size.clamp(MIN_FONT, MAX_FONT);
        if !crate::project::SAMPLE_RATES.contains(&self.default_sample_rate) {
            self.default_sample_rate = d.default_sample_rate;
        }
        self.custom = CustomColors {
            text: hex_or_none(&self.custom.text),
            accent: hex_or_none(&self.custom.accent),
            background: hex_or_none(&self.custom.background),
            button: hex_or_none(&self.custom.button),
        };
        self.ffmpeg_path = self.ffmpeg_path.trim().to_string();
        if !self.remember_recent {
            self.recent.clear();
        }
        self.recent.retain(|r| !r.is_empty());
        self.recent.truncate(12);
        self
    }

    pub fn load(path: &Path) -> Settings {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str::<Settings>(&s).ok())
            .unwrap_or_default()
            .normalized()
    }

    pub fn save(&self, path: &Path) -> crate::Result<()> {
        let text = serde_json::to_string_pretty(self)?;
        crate::store::atomic_write(path, text.as_bytes())
    }
}
