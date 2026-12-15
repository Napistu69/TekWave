//! The insert chain (project.json v2): an ordered list of processors on every track and on the
//! master. Built-in kinds are "builtin:param_eq", "builtin:graphic_eq" and "builtin:limiter".
//! A kind this TekWave does not know (from a newer version, or a plugin later) is kept, saved
//! back untouched and passed through silently, so nothing is ever lost.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const PARAM_EQ: &str = "builtin:param_eq";
pub const GRAPHIC_EQ: &str = "builtin:graphic_eq";
pub const LIMITER: &str = "builtin:limiter";
/// Most inserts on one track or the master.
pub const MAX_INSERTS: usize = 16;
/// Most bands in one parametric EQ.
pub const MAX_BANDS: usize = 8;

fn yes() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Insert {
    pub id: String,
    pub kind: String,
    /// Off = taken out of the chain completely (no sound, no delay).
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Bypassed = audio passes dry but keeps the processor's delay, so timing never jumps.
    #[serde(default)]
    pub bypass: bool,
    /// Tagged JSON for the kind (see ParamEq, GraphicEq, Limiter).
    #[serde(default)]
    pub params: Value,
    /// Opaque saved state (base64), for plugins in a later version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_blob: Option<String>,
    /// The preset this insert was loaded from, if any (file name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_ref: Option<String>,
    #[serde(flatten)]
    pub unknown: Map<String, Value>,
}

/// A built-in processor with typed, range-checked settings.
#[derive(Clone, Debug, PartialEq)]
pub enum Builtin {
    ParamEq(ParamEq),
    GraphicEq(GraphicEq),
    Limiter(Limiter),
}

impl Builtin {
    pub fn kind(&self) -> &'static str {
        match self {
            Builtin::ParamEq(_) => PARAM_EQ,
            Builtin::GraphicEq(_) => GRAPHIC_EQ,
            Builtin::Limiter(_) => LIMITER,
        }
    }
    /// Default settings for a kind (None if the kind is not built in).
    pub fn default_for(kind: &str) -> Option<Builtin> {
        match kind {
            PARAM_EQ => Some(Builtin::ParamEq(ParamEq::default())),
            GRAPHIC_EQ => Some(Builtin::GraphicEq(GraphicEq::default())),
            LIMITER => Some(Builtin::Limiter(Limiter::default())),
            _ => None,
        }
    }
    /// Read a kind's params. Missing fields take defaults; out-of-range numbers are clamped.
    /// Err only when the JSON has the wrong shape.
    pub fn parse(kind: &str, params: &Value) -> Result<Option<Builtin>, String> {
        let v = if params.is_null() { Value::Object(Map::new()) } else { params.clone() };
        let e = |e: serde_json::Error| format!("{kind}: {e}");
        Ok(match kind {
            PARAM_EQ => Some(Builtin::ParamEq(serde_json::from_value::<ParamEq>(v).map_err(e)?.clamped())),
            GRAPHIC_EQ => Some(Builtin::GraphicEq(serde_json::from_value::<GraphicEq>(v).map_err(e)?.clamped())),
            LIMITER => Some(Builtin::Limiter(serde_json::from_value::<Limiter>(v).map_err(e)?.clamped())),
            _ => None,
        })
    }
    pub fn to_params(&self) -> Value {
        match self {
            Builtin::ParamEq(p) => serde_json::to_value(p),
            Builtin::GraphicEq(p) => serde_json::to_value(p),
            Builtin::Limiter(p) => serde_json::to_value(p),
        }
        .unwrap_or(Value::Null)
    }
}

impl Insert {
    pub fn new(id: String, b: &Builtin) -> Insert {
        Insert { id, kind: b.kind().into(), enabled: true, bypass: false, params: b.to_params(), state_blob: None, preset_ref: None, unknown: Map::new() }
    }
    /// The typed settings, if this is a built-in kind with readable params.
    pub fn builtin(&self) -> Option<Builtin> {
        Builtin::parse(&self.kind, &self.params).ok().flatten()
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum BandType {
    Highpass,
    Lowpass,
    LowShelf,
    HighShelf,
    #[default]
    Peaking,
    Notch,
    Bandpass,
    /// A curve defined by analog time constants (RIAA, tape, FM and CD de-emphasis).
    TimeConstant,
}

fn q_default() -> f64 {
    0.707
}
fn one() -> f64 {
    1.0
}
fn two() -> u8 {
    2
}
fn ref_default() -> f64 {
    1000.0
}

/// One band of the parametric EQ. Fields a band type does not use are ignored.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct EqBand {
    #[serde(rename = "type")]
    pub kind: BandType,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Hz (10 Hz up to 0.45 x the sample rate; the processor applies the upper limit).
    #[serde(default = "ref_default")]
    pub freq: f64,
    /// Shelves and peaking, -24 to +24 dB.
    #[serde(default)]
    pub gain_db: f64,
    /// Peaking 0.1 to 18, notch 0.1 to 50, band-pass 0.1 to 18.
    #[serde(default = "q_default")]
    pub q: f64,
    /// Shelf slope S, 0.3 to 2 (1 = steepest without a bump).
    #[serde(default = "one")]
    pub slope: f64,
    /// High/low-pass order 1 to 8 (6 dB per octave each).
    #[serde(default = "two")]
    pub order: u8,
    /// Time-constant bands: poles and zeros in microseconds, gain set to 0 dB at ref_hz.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub poles_us: Vec<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zeros_us: Vec<f64>,
    #[serde(default = "ref_default")]
    pub ref_hz: f64,
}

impl Default for EqBand {
    fn default() -> Self {
        EqBand { kind: BandType::Peaking, enabled: true, freq: 1000.0, gain_db: 0.0, q: q_default(), slope: 1.0, order: 2, poles_us: Vec::new(), zeros_us: Vec::new(), ref_hz: 1000.0 }
    }
}

fn fin(v: f64, lo: f64, hi: f64, d: f64) -> f64 {
    if v.is_finite() { v.clamp(lo, hi) } else { d }
}

impl EqBand {
    pub fn clamped(&self) -> EqBand {
        let qmax = if self.kind == BandType::Notch { 50.0 } else { 18.0 };
        let tc = |v: &Vec<f64>| v.iter().copied().filter(|x| x.is_finite() && *x > 0.0).map(|x| x.clamp(1.0, 1_000_000.0)).take(4).collect::<Vec<_>>();
        EqBand {
            kind: self.kind,
            enabled: self.enabled,
            freq: fin(self.freq, 10.0, 96_000.0, 1000.0),
            gain_db: fin(self.gain_db, -24.0, 24.0, 0.0),
            q: fin(self.q, 0.1, qmax, q_default()),
            slope: fin(self.slope, 0.3, 2.0, 1.0),
            order: self.order.clamp(1, 8),
            poles_us: tc(&self.poles_us),
            zeros_us: tc(&self.zeros_us),
            ref_hz: fin(self.ref_hz, 10.0, 20_000.0, 1000.0),
        }
    }
    /// True when the band cannot change the sound.
    pub fn is_neutral(&self) -> bool {
        !self.enabled
            || (matches!(self.kind, BandType::Peaking | BandType::LowShelf | BandType::HighShelf) && self.gain_db == 0.0)
            || (self.kind == BandType::TimeConstant && self.poles_us.is_empty() && self.zeros_us.is_empty())
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ParamEq {
    #[serde(default)]
    pub bands: Vec<EqBand>,
    #[serde(default)]
    pub output_gain_db: f64,
}

impl ParamEq {
    pub fn clamped(&self) -> ParamEq {
        ParamEq { bands: self.bands.iter().take(MAX_BANDS).map(EqBand::clamped).collect(), output_gain_db: fin(self.output_gain_db, -24.0, 24.0, 0.0) }
    }
    pub fn is_flat(&self) -> bool {
        self.output_gain_db == 0.0 && self.bands.iter().all(EqBand::is_neutral)
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum GraphicMode {
    /// 31 bands, one third of an octave apart (ISO 266), 20 Hz to 20 kHz.
    #[default]
    ThirdOctave31,
    /// 10 bands, one octave apart, 31.5 Hz to 16 kHz.
    Octave10,
}

impl GraphicMode {
    pub fn bands(self) -> usize {
        match self {
            GraphicMode::ThirdOctave31 => 31,
            GraphicMode::Octave10 => 10,
        }
    }
    /// Exact centre frequencies, base-ten series from ISO 266 / IEC 61260 (1000 x 10^(n/10)).
    pub fn centres(self) -> Vec<f64> {
        match self {
            GraphicMode::ThirdOctave31 => (-17..=13).map(|n| 1000.0 * 10f64.powf(n as f64 / 10.0)).collect(),
            GraphicMode::Octave10 => (-15..=12).step_by(3).map(|n| 1000.0 * 10f64.powf(n as f64 / 10.0)).collect(),
        }
    }
    /// The names printed on the faders (ISO 266 preferred numbers).
    pub fn labels(self) -> Vec<&'static str> {
        const THIRD: [&str; 31] = ["20", "25", "31.5", "40", "50", "63", "80", "100", "125", "160", "200", "250", "315", "400", "500", "630", "800", "1k", "1.25k", "1.6k", "2k", "2.5k", "3.15k", "4k", "5k", "6.3k", "8k", "10k", "12.5k", "16k", "20k"];
        match self {
            GraphicMode::ThirdOctave31 => THIRD.to_vec(),
            GraphicMode::Octave10 => vec!["31.5", "63", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"],
        }
    }
}

fn twelve() -> f64 {
    12.0
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GraphicEq {
    #[serde(default)]
    pub mode: GraphicMode,
    /// One gain per band, low to high. Missing bands are 0 dB.
    #[serde(default)]
    pub gains_db: Vec<f64>,
    /// Fader range: 12 or 24 dB.
    #[serde(default = "twelve")]
    pub range_db: f64,
    #[serde(default)]
    pub output_gain_db: f64,
}

impl Default for GraphicEq {
    fn default() -> Self {
        GraphicEq { mode: GraphicMode::ThirdOctave31, gains_db: vec![0.0; 31], range_db: 12.0, output_gain_db: 0.0 }
    }
}

impl GraphicEq {
    pub fn clamped(&self) -> GraphicEq {
        let range = if self.range_db > 12.0 { 24.0 } else { 12.0 };
        let n = self.mode.bands();
        let mut g: Vec<f64> = self.gains_db.iter().take(n).map(|v| fin(*v, -range, range, 0.0)).collect();
        g.resize(n, 0.0);
        GraphicEq { mode: self.mode, gains_db: g, range_db: range, output_gain_db: fin(self.output_gain_db, -24.0, 24.0, 0.0) }
    }
    pub fn is_flat(&self) -> bool {
        self.output_gain_db == 0.0 && self.gains_db.iter().all(|g| *g == 0.0)
    }
}

fn ceiling_default() -> f64 {
    -1.0
}
fn lookahead_default() -> f64 {
    5.0
}
fn release_default() -> f64 {
    80.0
}

/// True-peak brickwall limiter. Ceiling in dBTP (true peak, 4x oversampled detection).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Limiter {
    /// 0 to +24 dB, applied before limiting.
    #[serde(default)]
    pub input_gain_db: f64,
    /// -6.0 to 0.0 dBTP; default -1.0 (common for streaming and podcasts; -0.1 for CD masters).
    #[serde(default = "ceiling_default")]
    pub ceiling_dbtp: f64,
    /// 1 to 10 ms.
    #[serde(default = "lookahead_default")]
    pub lookahead_ms: f64,
    /// 10 to 1000 ms.
    #[serde(default = "release_default")]
    pub release_ms: f64,
}

impl Default for Limiter {
    fn default() -> Self {
        Limiter { input_gain_db: 0.0, ceiling_dbtp: -1.0, lookahead_ms: 5.0, release_ms: 80.0 }
    }
}

impl Limiter {
    pub fn clamped(&self) -> Limiter {
        Limiter {
            input_gain_db: fin(self.input_gain_db, 0.0, 24.0, 0.0),
            ceiling_dbtp: fin(self.ceiling_dbtp, -6.0, 0.0, -1.0),
            lookahead_ms: fin(self.lookahead_ms, 1.0, 10.0, 5.0),
            release_ms: fin(self.release_ms, 10.0, 1000.0, 80.0),
        }
    }
}
