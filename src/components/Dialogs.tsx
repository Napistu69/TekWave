import { useEffect, useState } from "react";
import { ExternalLink, Download, Stethoscope } from "lucide-react";
import { Modal } from "./Modal";
import { LINKS, VERSION, api, pickSaveAudio } from "../lib/api";
import { errText, lufsText } from "../lib/format";
import { DEFAULT_SETTINGS, FONT_FAMILIES, MAX_FONT, MIN_FONT, SAMPLE_RATES, THEMES, normalizeSettings } from "../lib/theme";
import type { DiagnoseSummary, Dither, ExportPreset, ExportReport, FfmpegStatus, Settings, ThemeName } from "../lib/types";
import { DITHERS, LOUDNESS_TARGETS, targetFor, usesDither } from "../lib/exportPresets";

export const EXPORT_FORMATS: { id: string; label: string; ext: string; ffmpeg: boolean }[] = [
  { id: "wav16", label: "WAV 16-bit", ext: "wav", ffmpeg: false },
  { id: "wav24", label: "WAV 24-bit", ext: "wav", ffmpeg: false },
  { id: "wav32f", label: "WAV 32-bit float", ext: "wav", ffmpeg: false },
  { id: "flac16", label: "FLAC 16-bit", ext: "flac", ffmpeg: false },
  { id: "flac24", label: "FLAC 24-bit", ext: "flac", ffmpeg: false },
  { id: "mp3", label: "MP3 (320 kbps)", ext: "mp3", ffmpeg: true },
  { id: "opus", label: "Opus", ext: "opus", ffmpeg: true },
  { id: "ogg", label: "Ogg Vorbis", ext: "ogg", ffmpeg: true },
  { id: "m4a", label: "M4A (AAC)", ext: "m4a", ffmpeg: true },
];
export { LOUDNESS_TARGETS };

export function ExportModal({ name, ffmpeg, loop, onClose, onDone, onError }: {
  name: string; ffmpeg: FfmpegStatus | null; loop: { on: boolean; start: number; end: number }; onClose(): void; onDone(r: ExportReport): void; onError(m: string): void;
}) {
  const [format, setFormat] = useState("wav24");
  const [target, setTarget] = useState("-16");
  const [range, setRange] = useState<"all" | "loop">("all");
  const [busy, setBusy] = useState(false);
  const [dither, setDither] = useState<Dither>("tpdf");
  const [presets, setPresets] = useState<ExportPreset[]>([]);
  const [preset, setPreset] = useState("");
  useEffect(() => { api.exportPresets().then(setPresets).catch(() => setPresets([])); }, []);
  function choose(id: string) {
    setPreset(id);
    const p = presets.find((x) => x.id === id);
    if (!p) return;
    setFormat(p.format);
    setTarget(targetFor(p) ?? "none");
    setDither(p.dither);
  }
  const can = (id: string) => !EXPORT_FORMATS.find((f) => f.id === id)?.ffmpeg || !!ffmpeg?.formats.includes(id);
  async function go() {
    const f = EXPORT_FORMATS.find((x) => x.id === format)!;
    const path = await pickSaveAudio(name, f.ext);
    if (!path) return;
    const t = LOUDNESS_TARGETS.find((x) => x.id === target)!;
    setBusy(true);
    try {
      const r = await api.exportMixdown({ path, format, lufs: t.lufs, peakDb: t.peak, rmsDb: t.rms, ceilingDb: t.ceiling, dither, start: range === "loop" ? loop.start : null, end: range === "loop" ? loop.end : null });
      onDone(r);
    } catch (e) { onError(errText(e)); } finally { setBusy(false); }
  }
  return (
    <Modal title="Export mixdown" onClose={onClose}>
      {presets.length > 0 && (
        <>
          <h3>Preset</h3>
          <select value={preset} onChange={(e) => choose(e.target.value)} aria-label="Export preset">
            <option value="">Choose your own</option>
            {presets.map((p) => <option key={p.id} value={p.id} disabled={!can(p.format)}>{p.label}</option>)}
          </select>
          {presets.find((p) => p.id === preset) ? <p className="hint">{presets.find((p) => p.id === preset)!.note}</p> : null}
        </>
      )}
      <h3>Format</h3>
      <div className="fmt-grid">
        {EXPORT_FORMATS.map((f) => (
          <label key={f.id} className={"fmt" + (format === f.id ? " on" : "") + (can(f.id) ? "" : " off")} title={can(f.id) ? f.label : "Needs FFmpeg. Install it, or set its path in Settings."}>
            <input type="radio" name="fmt" value={f.id} checked={format === f.id} disabled={!can(f.id)} onChange={() => { setFormat(f.id); setPreset(""); }} />{f.label}
          </label>
        ))}
      </div>
      {!ffmpeg?.found ? <p className="hint">MP3, Opus, Ogg and M4A use FFmpeg, a free separate program. TekWave did not find it. <button className="linkish" onClick={() => void api.openUrl(LINKS.ffmpeg)}>Get FFmpeg</button></p> : <p className="hint">FFmpeg found: {ffmpeg.version}</p>}
      <h3>Loudness</h3>
      <select value={target} onChange={(e) => { setTarget(e.target.value); setPreset(""); }} aria-label="Loudness target">
        {LOUDNESS_TARGETS.map((t) => <option key={t.id} value={t.id}>{t.label}</option>)}
      </select>
      <p className="hint">LUFS and RMS targets also keep peaks under a ceiling (-1 dB unless shown) so nothing distorts.</p>
      {usesDither(format) && (
        <>
          <h3>Dither</h3>
          <div className="seg">
            {DITHERS.map((d) => <button key={d.id} className={dither === d.id ? "on" : ""} title={d.hint} onClick={() => { setDither(d.id); setPreset(""); }}>{d.label}</button>)}
          </div>
        </>
      )}
      <h3>Range</h3>
      <div className="seg">
        <button className={range === "all" ? "on" : ""} onClick={() => setRange("all")}>Whole project</button>
        <button className={range === "loop" ? "on" : ""} disabled={!(loop.end > loop.start)} title={loop.end > loop.start ? "" : "Drag across the ruler to set a loop first"} onClick={() => setRange("loop")}>Loop only</button>
      </div>
      <div className="row-btns">
        <button className="btn" disabled={busy || !can(format)} onClick={() => void go()}><Download className="icon" />{busy ? "Exporting..." : "Export"}</button>
        <button className="btn ghost" onClick={onClose}>Cancel</button>
      </div>
    </Modal>
  );
}

export function exportSummary(r: ExportReport): string {
  return "Exported " + r.path.split(/[\\/]/).pop() + " (" + r.seconds.toFixed(1) + " s, " + lufsText(r.after.integratedLufs) + (r.peakLimited ? ", held by the peak ceiling" : "") + ")";
}

export function SettingsModal({ initial, onSave, onSaveAndClose, onPreview, onClose }: { initial: Settings; onSave(s: Settings): Promise<unknown>; onSaveAndClose(s: Settings): Promise<void>; onPreview(s: Settings): void; onClose(): void }) {
  const [s, setS] = useState<Settings>(initial);
  const [ff, setFf] = useState<FfmpegStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const up = (patch: Partial<Settings>) => setS((x) => normalizeSettings({ ...x, ...patch }));
  const color = (k: keyof Settings["custom"], v: string) => setS((x) => normalizeSettings({ ...x, theme: "custom", custom: { ...x.custom, [k]: v } }));
  const preset = (t: ThemeName) => up({ theme: t });
  const shown = (k: keyof Settings["custom"]) => s.custom[k] ?? defaultColor(s.theme, k);
  // Live preview while the dialog is open; Cancel restores the saved look.
  useEffect(() => { onPreview(s); }, [s, onPreview]);
  return (
    <Modal title="Settings" onClose={onClose} wide>
      <div className="set-group">
        <h3>Theme</h3>
        <div className="theme-cards">
          {(["ember", "jungle"] as const).map((k) => (
            <button key={k} className={"theme-card" + (s.theme === k ? " on" : "")} style={{ background: "linear-gradient(135deg, " + THEMES[k].vars.bg1 + ", " + THEMES[k].vars.bg3 + ")", color: THEMES[k].vars.text }} onClick={() => preset(k)}>
              <span className="tc-chip" style={{ background: THEMES[k].vars.button, color: THEMES[k].vars.buttonText }}>Aa</span>{THEMES[k].label}
            </button>
          ))}
          <button className={"theme-card" + (s.theme === "custom" ? " on" : "")} style={{ background: "linear-gradient(135deg, " + shown("background") + ", " + shown("accent") + ")", color: shown("text") }} onClick={() => preset("custom")}><span className="tc-chip" style={{ background: shown("button") }}>Aa</span>Custom</button>
        </div>
        <div className="color-row">
          {(["text", "accent", "background", "button"] as const).map((k) => (
            <label key={k} className="pick">{k === "button" ? "Buttons" : k[0].toUpperCase() + k.slice(1)}
              <input type="color" value={shown(k)} onChange={(e) => color(k, e.target.value)} aria-label={k + " colour"} />
            </label>
          ))}
        </div>
        <div className="row-btns"><button className="btn ghost small" onClick={() => up({ theme: "ember", custom: { ...DEFAULT_SETTINGS.custom } })}>Reset to Ember</button></div>
      </div>
      <div className="set-group">
        <h3>Text</h3>
        <div className="form-row">
          <label>Font<select value={s.fontFamily} onChange={(e) => up({ fontFamily: e.target.value })}>{FONT_FAMILIES.map((f) => <option key={f}>{f}</option>)}</select></label>
          <label>Size<input type="number" min={MIN_FONT} max={MAX_FONT} value={s.fontSize} onChange={(e) => up({ fontSize: Number(e.target.value) })} /></label>
        </div>
      </div>
      <div className="set-group">
        <h3>Editing</h3>
        <div className="form-row">
          <label>New project sample rate<select value={s.defaultSampleRate} onChange={(e) => up({ defaultSampleRate: Number(e.target.value) })}>{SAMPLE_RATES.map((r) => <option key={r} value={r}>{r.toLocaleString()} Hz</option>)}</select></label>
          <label className="check"><input type="checkbox" checked={s.rippleDefault} onChange={(e) => up({ rippleDefault: e.target.checked })} />Delete closes the gap (ripple)</label>
          <label className="check"><input type="checkbox" checked={s.closeGaps} onChange={(e) => up({ closeGaps: e.target.checked })} />Shorten pauses and speed changes move later clips (close the gap)</label>
          <label className="check"><input type="checkbox" checked={s.snap} onChange={(e) => up({ snap: e.target.checked })} />Snap on</label>
        </div>
      </div>
      <div className="set-group">
        <h3>FFmpeg (optional, for MP3 / Opus / Ogg / M4A)</h3>
        <div className="form-row">
          <label style={{ flex: 1 }}>Path to ffmpeg.exe (leave empty to look next to TekWave and on PATH)<input type="text" value={s.ffmpegPath} placeholder={"C:\\ffmpeg\\bin\\ffmpeg.exe"} onChange={(e) => setS({ ...s, ffmpegPath: e.target.value })} /></label>
          <button className="btn ghost small" disabled={busy} onClick={async () => { setBusy(true); try { await onSave(s); setFf(await api.ffmpeg()); } catch (e) { setFf({ found: false, path: null, version: errText(e), formats: [] }); } finally { setBusy(false); } }}>Check</button>
        </div>
        {ff ? <p className="hint">{ff.found ? "Found: " + ff.version : "Not found." + (ff.version ? " " + ff.version : "")}</p> : null}
      </div>
      <div className="set-group">
        <h3>Privacy</h3>
        <label className="check"><input type="checkbox" checked={s.updateCheck} onChange={(e) => up({ updateCheck: e.target.checked })} />Show a "Check for updates" button in About (opens the releases page in your browser; TekWave itself never goes online)</label>
        <label className="check"><input type="checkbox" checked={s.rememberRecent} onChange={(e) => up({ rememberRecent: e.target.checked })} />Remember recent projects</label>
      </div>
      <div className="row-btns">
        <button className="btn" onClick={() => void onSaveAndClose(s)}>Save</button>
        <button className="btn ghost" onClick={onClose}>Cancel</button>
      </div>
    </Modal>
  );
}

function defaultColor(theme: ThemeName, k: keyof Settings["custom"]): string {
  const v = THEMES[theme === "jungle" ? "jungle" : "ember"].vars;
  return k === "text" ? v.text : k === "accent" ? v.accent : k === "background" ? v.bg2 : v.button;
}

export function AboutModal({ updateCheck, onClose }: { updateCheck: boolean; onClose(): void }) {
  const [diag, setDiag] = useState<DiagnoseSummary | null>(null);
  const [busy, setBusy] = useState(false);
  const link = (url: string, label: string) => <button className="btn ghost small" onClick={() => void api.openUrl(url)}><ExternalLink className="icon" />{label}</button>;
  return (
    <Modal title="About TekWave" onClose={onClose}>
      <div className="about">
        <img src="/icon.png" alt="" className="about-icon" />
        <div className="brand brand-lg"><span className="tek">Tek</span><span className="wave">Wave</span></div>
        <div className="muted">Version {VERSION} · MIT License · 2026 TekTribe / Napištu</div>
        <p>Record, cut and mix podcasts, voice and music on your own computer. Everything stays on your PC: no account, no cloud, no tracking. Projects are plain folders you can open in any tool.</p>
        <div className="row-btns center">
          {link(LINKS.github, "GitHub")}
          {link(LINKS.overseer, "overseer.ae")}
          {updateCheck ? link(LINKS.releases, "Check for updates") : null}
        </div>
        <h3>Built with</h3>
        <p className="small muted">Tauri, React, cpal, claxon, lewton, nanomp3, aac-decoder, alac, flacenc, hound, rubato, ebur128, realfft, rtrb, nnnoiseless, Signalsmith Stretch, Lucide icons and more, all under MIT, Apache-2.0, BSD, ISC, Zlib or Unicode licences. Full list: THIRD_PARTY_NOTICES.md. FFmpeg is never bundled; if you install it, TekWave runs it as a separate program.</p>
        <div className="row-btns center">
          <button className="btn ghost small" disabled={busy} onClick={async () => { setBusy(true); try { setDiag(await api.diagnose()); } catch (e) { setDiag({ ok: false, passed: 0, total: 0, text: errText(e) }); } finally { setBusy(false); } }}><Stethoscope className="icon" />{busy ? "Checking..." : "Run self-check"}</button>
        </div>
        {diag ? <pre className="diag">{diag.ok ? "PASS " : "FAIL "}{diag.passed}/{diag.total}{"\n"}{diag.text}</pre> : null}
      </div>
    </Modal>
  );
}
