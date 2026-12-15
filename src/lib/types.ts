// Shapes shared with src-tauri. Project fields are snake_case (project.json v2);
// command results and settings are camelCase.

export type Edge = "in" | "out";
export type Curve = "linear" | "equal_power";
export type TrackView = "wave" | "spectrogram";

export interface Asset { file: string; hash: string; rate: number; channels: number; frames: number; origin: { kind: string; name: string } }
export interface Track { id: string; name: string; gain_db: number; pan: number; mute: boolean; solo: boolean; arm: boolean; color: string; view: TrackView; inserts: Insert[] }
export interface Clip { id: string; track: string; asset: string; pos: number; src_start: number; len: number; gain_db: number; name: string }
export interface Fade { clip: string; edge: Edge; len: number; curve: Curve }
export interface Eq3 { low_freq: number; low_gain_db: number; mid_freq: number; mid_gain_db: number; mid_q: number; high_freq: number; high_gain_db: number }
/** One processor in a track's or the master's chain (crates/tekwave-core/src/fx.rs). */
export interface Insert { id: string; kind: string; enabled: boolean; bypass: boolean; params: unknown }
export type BandType = "highpass" | "lowpass" | "low_shelf" | "high_shelf" | "peaking" | "notch" | "bandpass" | "time_constant";
export interface EqBand { type: BandType; enabled: boolean; freq: number; gain_db: number; q: number; slope: number; order: number; poles_us?: number[]; zeros_us?: number[]; ref_hz: number }
export interface ParamEq { bands: EqBand[]; output_gain_db: number }
export interface GraphicEq { mode: "third_octave31" | "octave10"; gains_db: number[]; range_db: number; output_gain_db: number }
export interface Limiter { input_gain_db: number; ceiling_dbtp: number; lookahead_ms: number; release_ms: number }
export interface Gate { threshold_db: number; close_db: number; range_db: number; ratio: number; attack_ms: number; hold_ms: number; release_ms: number; lookahead_ms: number }
export interface Compressor { threshold_db: number; ratio: number; knee_db: number; attack_ms: number; release_ms: number; makeup_db: number; auto_makeup: boolean; lookahead_ms: number; mix: number; rms_ms: number; sc_hpf_hz: number; sidechain: string | null }
export interface Master { gain_db: number; inserts: Insert[] }
export interface Marker { id: string; pos: number; text: string }
export interface Project {
  format: string; version: number; name: string; sample_rate: number;
  assets: Record<string, Asset>; tracks: Track[]; clips: Clip[]; fades: Fade[]; markers: Marker[];
  master: Master; next_id: number;
}
export interface HistoryState { canUndo: boolean; canRedo: boolean; undoLabel: string | null; redoLabel: string | null; dirty: boolean; steps: number }
export interface ProjectView { project: Project; history: HistoryState; path: string | null; saveKind: "folder" | "zip" | null; length: number; loaded: string[]; problems: string[] }
export interface Outcome { select: string[]; created: string[] }
export interface EditResult { view: ProjectView; outcome: Outcome }
export interface ImportResult { view: ProjectView; clips: string[]; errors: string[] }
export interface FxResult { view: ProjectView; note: string }

/** Non-destructive edits, as in crates/tekwave-core/src/edit.rs. */
export type Edit =
  | { op: "rename"; name: string }
  | { op: "add_track"; name?: string | null; index?: number | null }
  | { op: "remove_track"; track: string }
  | { op: "move_track"; track: string; to: number }
  | { op: "set_track"; track: string; name?: string; gain_db?: number; pan?: number; mute?: boolean; solo?: boolean; arm?: boolean; color?: string; view?: TrackView }
  | { op: "move_clips"; clips: string[]; delta: number; track_offset?: number }
  | { op: "trim_clip"; clip: string; edge: Edge; to: number }
  | { op: "split"; clips: string[]; at: number }
  | { op: "delete_clips"; clips: string[]; ripple?: boolean }
  | { op: "duplicate_clips"; clips: string[] }
  | { op: "set_clip_gain"; clips: string[]; gain_db: number }
  | { op: "set_fade"; clip: string; edge: Edge; len: number; curve?: Curve }
  | { op: "add_marker"; pos: number; text?: string }
  | { op: "move_marker"; marker: string; pos: number }
  | { op: "rename_marker"; marker: string; text: string }
  | { op: "remove_marker"; marker: string }
  | { op: "add_insert"; target: string; kind: string; params?: unknown; index?: number | null; preset_ref?: string | null }
  | { op: "set_insert"; target: string; id: string; enabled?: boolean; bypass?: boolean; params?: unknown; preset_ref?: string }
  | { op: "remove_insert"; target: string; id: string }
  | { op: "move_insert"; target: string; id: string; to: number }
  | { op: "set_master_gain"; gain_db: number }
  | { op: "batch"; label: string; edits: Edit[] };

/** Destructive clip processing: writes new audio files; the originals stay in the project folder. */
export type ClipFx =
  | { kind: "reverse" }
  | { kind: "silence"; start?: number | null; end?: number | null }
  | { kind: "gain"; db: number }
  | { kind: "normalize_peak"; db: number }
  | { kind: "normalize_lufs"; lufs: number }
  | { kind: "eq"; params: Eq3 }
  | { kind: "fade"; edge: Edge; len: number; curve?: Curve }
  | { kind: "remove_dc" }
  | { kind: "invert" }
  | { kind: "truncate_silence"; threshold_db: number; min_ms: number; keep_ms: number; ripple?: boolean }
  | { kind: "denoise"; mix: number }
  | { kind: "normalize_rms"; db: number }
  | { kind: "stretch"; tempo: number; semitones: number; ripple?: boolean }
  | { kind: "auto_duck"; control_track: string; duck_db: number; threshold_db: number; fade_down_ms: number; fade_up_ms: number; min_pause_ms: number };

export interface Measurement { integratedLufs: number | null; samplePeakDb: number; truePeakDb: number; rmsDb: number }
export interface ExportRequest { path: string; format: string; lufs?: number | null; peakDb?: number | null; start?: number | null; end?: number | null; dither?: Dither | null; rmsDb?: number | null; ceilingDb?: number | null }
export type Dither = "tpdf" | "shaped" | "none";
export interface ExportPreset { id: string; label: string; format: string; lufs: number | null; peakDb: number | null; rmsDb: number | null; ceilingDb: number | null; dither: Dither; note: string }
export interface ExportReport { path: string; format: string; seconds: number; before: Measurement; after: Measurement; gainDb: number; peakLimited: boolean; skipped: string[] }
export interface FfmpegStatus { found: boolean; path: string | null; version: string | null; formats: string[] }
export interface DeviceInfo { name: string; isDefault: boolean; channels: number; sampleRate: number }
export interface DeviceList { host: string; inputs: DeviceInfo[]; outputs: DeviceInfo[] }
export interface OutputInfo { name: string; sampleRate: number; channels: number; converting: boolean }
export interface Meter { peak: [number, number]; rms: [number, number]; clipped: boolean; lufsMomentary: number | null; lufsShort: number | null }
export interface TransportState {
  position: number; rate: number; length: number; playing: boolean; recording: boolean; recordedFrames: number;
  loopOn: boolean; loopStart: number; loopEnd: number; master: Meter; input: Meter; output: OutputInfo | null;
  gainReduction: GainReduction[];
}
export interface GainReduction { target: string; db: number }
export interface DiagnoseSummary { ok: boolean; passed: number; total: number; text: string }

export type ThemeName = "ember" | "jungle" | "custom";
export interface CustomColors { text: string | null; accent: string | null; background: string | null; button: string | null }
export interface Settings {
  theme: ThemeName; custom: CustomColors; fontFamily: string; fontSize: number; defaultSampleRate: number;
  rippleDefault: boolean; closeGaps: boolean; snap: boolean; ffmpegPath: string; updateCheck: boolean; inputDevice: string; outputDevice: string;
  rememberRecent: boolean; recent: string[];
}
