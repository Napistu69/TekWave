// Typed wrappers round the Rust commands in src-tauri/src/lib.rs, plus the file dialogs.
import type {
  ClipFx, DeviceList, DiagnoseSummary, Edit, EditResult, ExportPreset, ExportReport, ExportRequest, FfmpegStatus, FxResult, ImportResult, Measurement, ProjectView, Settings, TransportState,
} from "./types";
import type { EqPreset } from "../components/InsertChain";

export const isDesktop = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
export const VERSION = "0.2.1";
export const LINKS = { github: "https://github.com/Napistu69/TekWave", releases: "https://github.com/Napistu69/TekWave/releases", overseer: "https://overseer.ae", ffmpeg: "https://ffmpeg.org/download.html" };
export const AUDIO_EXTS = ["wav", "wave", "flac", "mp3", "ogg", "oga", "m4a", "mp4", "aac", "aif", "aiff", "opus", "wma", "webm", "mka"];

/** Every Rust command the window calls. A test checks each one is registered in lib.rs. */
export const COMMANDS = [
  "new_project", "open_project", "save_project", "save_project_as", "create_demo_project", "get_project_state",
  "apply_edit", "undo", "redo", "apply_clip_dsp", "eq_presets",
  "import_audio", "export_mixdown", "export_presets", "get_waveform_peaks", "get_spectrogram", "measure_loudness",
  "list_audio_devices", "transport_play", "transport_pause", "transport_stop", "transport_seek", "transport_set_loop", "record_start", "record_stop", "get_transport_state",
  "get_settings", "save_settings", "diagnose_summary", "check_ffmpeg", "open_external_url",
] as const;
export type Command = (typeof COMMANDS)[number];

async function call<T>(cmd: Command, args?: Record<string, unknown>): Promise<T> {
  if (!isDesktop) throw new Error("This is the TekWave window preview. Run the TekWave desktop app to edit audio.");
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(cmd, args);
}

export const api = {
  newProject: (name?: string, sampleRate?: number) => call<ProjectView>("new_project", { name: name ?? null, sampleRate: sampleRate ?? null }),
  openProject: (path: string) => call<ProjectView>("open_project", { path }),
  saveProject: () => call<string>("save_project"),
  saveProjectAs: (path: string) => call<string>("save_project_as", { path }),
  createDemo: () => call<ProjectView>("create_demo_project"),
  projectState: () => call<ProjectView>("get_project_state"),
  edit: (edit: Edit) => call<EditResult>("apply_edit", { edit }),
  undo: () => call<ProjectView>("undo"),
  redo: () => call<ProjectView>("redo"),
  clipFx: (clips: string[], fx: ClipFx) => call<FxResult>("apply_clip_dsp", { clips, fx }),
  importAudio: (paths: string[], track: string | null, pos: number) => call<ImportResult>("import_audio", { paths, track, pos }),
  exportMixdown: (request: ExportRequest) => call<ExportReport>("export_mixdown", { request }),
  exportPresets: () => call<ExportPreset[]>("export_presets"),
  peaks: (asset: string, channel: number, start: number, end: number, columns: number) => call<number[]>("get_waveform_peaks", { asset, channel, start, end, columns }),
  spectrogram: (asset: string, start: number, end: number, columns: number, rows: number) => call<ArrayBuffer>("get_spectrogram", { asset, start, end, columns, rows }),
  loudness: (clip: string | null) => call<Measurement>("measure_loudness", { clip }),
  devices: () => call<DeviceList>("list_audio_devices"),
  play: () => call<TransportState>("transport_play"),
  pause: () => call<TransportState>("transport_pause"),
  stop: () => call<TransportState>("transport_stop"),
  seek: (frame: number) => call<TransportState>("transport_seek", { frame: Math.max(0, Math.round(frame)) }),
  setLoop: (on: boolean, start: number, end: number) => call<TransportState>("transport_set_loop", { on, start: Math.round(start), end: Math.round(end) }),
  recordStart: () => call<TransportState>("record_start"),
  recordStop: () => call<EditResult>("record_stop"),
  transport: () => call<TransportState>("get_transport_state"),
  getSettings: () => call<Settings>("get_settings"),
  saveSettings: (settings: Settings) => call<Settings>("save_settings", { settings }),
  diagnose: () => call<DiagnoseSummary>("diagnose_summary"),
  ffmpeg: () => call<FfmpegStatus>("check_ffmpeg"),
  eqPresets: () => call<EqPreset[]>("eq_presets"),
  openUrl: (url: string) => call<void>("open_external_url", { url }),
};

/** Spectrogram reply: 8-byte header (columns, rows as u32 LE) then rows x columns bytes. */
export function unpackSpectrogram(buf: ArrayBuffer): { columns: number; rows: number; data: Uint8Array } {
  const dv = new DataView(buf);
  const columns = dv.getUint32(0, true);
  const rows = dv.getUint32(4, true);
  return { columns, rows, data: new Uint8Array(buf, 8, columns * rows) };
}

// ---- Dialogs ----
export async function pickAudioFiles(): Promise<string[]> {
  if (!isDesktop) return [];
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ multiple: true, title: "Import audio", filters: [{ name: "Audio", extensions: AUDIO_EXTS }] });
  return r == null ? [] : Array.isArray(r) ? r : [r];
}

export async function pickProject(): Promise<string | null> {
  if (!isDesktop) return null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ multiple: false, title: "Open a TekWave project (its project.json, or a .zip)", filters: [{ name: "TekWave project", extensions: ["json", "zip"] }] });
  return typeof r === "string" ? r : null;
}

export async function pickSaveProject(name: string): Promise<string | null> {
  if (!isDesktop) return null;
  const { save } = await import("@tauri-apps/plugin-dialog");
  return save({ title: "Save project (a .tekwave folder, or a .zip file)", defaultPath: (name || "Untitled") + ".tekwave", filters: [{ name: "TekWave project folder", extensions: ["tekwave"] }, { name: "TekWave project zip", extensions: ["zip"] }] });
}

export async function pickSaveAudio(name: string, ext: string): Promise<string | null> {
  if (!isDesktop) return null;
  const { save } = await import("@tauri-apps/plugin-dialog");
  return save({ title: "Export mixdown", defaultPath: (name || "Mixdown") + "." + ext, filters: [{ name: ext.toUpperCase() + " audio", extensions: [ext] }] });
}

export async function confirmDiscard(): Promise<boolean> {
  if (!isDesktop) return true;
  const { ask } = await import("@tauri-apps/plugin-dialog");
  return ask("This project has unsaved changes. Continue without saving?", { title: "TekWave", kind: "warning", okLabel: "Discard changes", cancelLabel: "Cancel" });
}

export async function onDropFiles(cb: (paths: string[]) => void): Promise<() => void> {
  if (!isDesktop) return () => {};
  const { getCurrentWebview } = await import("@tauri-apps/api/webview");
  return getCurrentWebview().onDragDropEvent((e) => { if (e.payload.type === "drop") cb(e.payload.paths); });
}
