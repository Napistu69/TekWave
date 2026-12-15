import { ChevronUp, ChevronDown, Trash2, Plus, Power } from "lucide-react";
import { CommitSlider } from "./CommitSlider";
import { GrMeter } from "./GrMeter";
import { dbText } from "../lib/format";
import type { BandType, Compressor, Edit, EqBand, Gate, GraphicEq, Insert, Limiter, ParamEq, Track } from "../lib/types";

export const PARAM_EQ = "builtin:param_eq";
export const GRAPHIC_EQ = "builtin:graphic_eq";
export const LIMITER = "builtin:limiter";
export const GATE = "builtin:gate";
export const COMPRESSOR = "builtin:compressor";
const NAMES: Record<string, string> = { [PARAM_EQ]: "Parametric EQ", [GRAPHIC_EQ]: "Graphic EQ", [LIMITER]: "Limiter", [GATE]: "Noise gate", [COMPRESSOR]: "Compressor" };
const BAND_TYPES: { v: BandType; label: string }[] = [
  { v: "peaking", label: "Bell" }, { v: "low_shelf", label: "Low shelf" }, { v: "high_shelf", label: "High shelf" },
  { v: "highpass", label: "High-pass" }, { v: "lowpass", label: "Low-pass" }, { v: "notch", label: "Notch" }, { v: "bandpass", label: "Band-pass" },
];
const THIRD = ["20", "25", "31.5", "40", "50", "63", "80", "100", "125", "160", "200", "250", "315", "400", "500", "630", "800", "1k", "1.25k", "1.6k", "2k", "2.5k", "3.15k", "4k", "5k", "6.3k", "8k", "10k", "12.5k", "16k", "20k"];
const OCTAVE = ["31.5", "63", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];

/** A factory EQ preset, as sent by the eq_presets command. */
export interface EqPreset { file: string; name: string; note: string; source: string; params: ParamEq }

const hz = (x: number) => (x >= 1000 ? (x / 1000).toFixed(x >= 10000 ? 0 : 1) + "k" : String(Math.round(x)));
// Log-scale frequency slider: 0..1000 maps to 10 Hz..22 kHz.
const toPos = (f: number) => Math.round((Math.log(f / 10) / Math.log(2200)) * 1000);
const toHz = (p: number) => Math.round(10 * Math.pow(2200, p / 1000));
const newBand = (): EqBand => ({ type: "peaking", enabled: true, freq: 1000, gain_db: 0, q: 0.707, slope: 1, order: 2, ref_hz: 1000 });

/** The effects chain of one track (or the master): add, switch off, bypass, reorder, remove, adjust. */
export function InsertChain({ target, inserts, master, presets, tracks = [], gr, onEdit }: {
  target: string; inserts: Insert[]; master: boolean; presets: EqPreset[]; tracks?: Track[]; gr?: { db: number; live: boolean }; onEdit(e: Edit): void;
}) {
  const add = (kind: string) => onEdit({ op: "add_insert", target, kind });
  const dynamics = inserts.some((i) => i.enabled && [GATE, COMPRESSOR, LIMITER].includes(i.kind));
  return (
    <div className="chain">
      {dynamics && gr ? <GrMeter db={gr.db} live={gr.live} /> : null}
      {inserts.length === 0 ? <p className="hint">No effects yet. Add one below.</p> : null}
      {inserts.map((ins, i) => (
        <div key={ins.id} className={"insert" + (ins.enabled ? "" : " off")}>
          <div className="insert-head">
            <button className={"btn icon-btn small" + (ins.enabled ? " on" : "")} title={ins.enabled ? "Turn off (takes it out completely)" : "Turn on"} aria-label={(ins.enabled ? "Turn off " : "Turn on ") + (NAMES[ins.kind] ?? ins.kind)} onClick={() => onEdit({ op: "set_insert", target, id: ins.id, enabled: !ins.enabled })}><Power className="icon" /></button>
            <span className="insert-name">{NAMES[ins.kind] ?? ins.kind}</span>
            <label className="check small" title="Hear it without this effect (keeps its timing)"><input type="checkbox" checked={ins.bypass} onChange={(e) => onEdit({ op: "set_insert", target, id: ins.id, bypass: e.target.checked })} />Bypass</label>
            <button className="btn icon-btn small" disabled={i === 0} title="Move up" aria-label="Move up" onClick={() => onEdit({ op: "move_insert", target, id: ins.id, to: i - 1 })}><ChevronUp className="icon" /></button>
            <button className="btn icon-btn small" disabled={i === inserts.length - 1} title="Move down" aria-label="Move down" onClick={() => onEdit({ op: "move_insert", target, id: ins.id, to: i + 1 })}><ChevronDown className="icon" /></button>
            <button className="btn icon-btn small danger" title="Remove" aria-label="Remove effect" onClick={() => onEdit({ op: "remove_insert", target, id: ins.id })}><Trash2 className="icon" /></button>
          </div>
          {ins.kind === PARAM_EQ ? <ParamEqEditor p={ins.params as ParamEq} presets={presets} set={(params, preset_ref) => onEdit({ op: "set_insert", target, id: ins.id, params, preset_ref: preset_ref ?? "" })} /> : null}
          {ins.kind === GRAPHIC_EQ ? <GraphicEqEditor g={ins.params as GraphicEq} set={(params) => onEdit({ op: "set_insert", target, id: ins.id, params })} /> : null}
          {ins.kind === GATE ? <GateEditor g={ins.params as Gate} set={(params) => onEdit({ op: "set_insert", target, id: ins.id, params })} /> : null}
          {ins.kind === COMPRESSOR ? <CompressorEditor c={ins.params as Compressor} keys={tracks.filter((t) => t.id !== target)} set={(params) => onEdit({ op: "set_insert", target, id: ins.id, params })} /> : null}
          {ins.kind === LIMITER ? <LimiterEditor l={ins.params as Limiter} set={(params) => onEdit({ op: "set_insert", target, id: ins.id, params })} /> : null}
        </div>
      ))}
      <div className="fx-grid">
        <button className="btn ghost small" onClick={() => add(PARAM_EQ)}><Plus className="icon" />Parametric EQ</button>
        <button className="btn ghost small" onClick={() => add(GRAPHIC_EQ)}><Plus className="icon" />Graphic EQ</button>
        <button className="btn ghost small" title="Quiets the gaps between sounds" onClick={() => add(GATE)}><Plus className="icon" />Noise gate</button>
        <button className="btn ghost small" title="Evens out loud and quiet parts" onClick={() => add(COMPRESSOR)}><Plus className="icon" />Compressor</button>
        {master ? <button className="btn ghost small" title="True-peak limiter, -1.0 dBTP ceiling" onClick={() => add(LIMITER)}><Plus className="icon" />Limiter</button> : null}
      </div>
    </div>
  );
}

function ParamEqEditor({ p, presets, set }: { p: ParamEq; presets: EqPreset[]; set(p: ParamEq, preset?: string): void }) {
  const bands = p.bands ?? [];
  const setBand = (i: number, patch: Partial<EqBand>) => set({ ...p, bands: bands.map((b, j) => (j === i ? { ...b, ...patch } : b)) });
  return (
    <div className="eq">
      {presets.length ? (
        <select className="small" aria-label="EQ preset" value="" onChange={(e) => { const pr = presets.find((x) => x.file === e.target.value); if (pr) set(pr.params, pr.file); }}>
          <option value="">Load a preset...</option>
          {presets.map((pr) => <option key={pr.file} value={pr.file} title={pr.note}>{pr.name}</option>)}
        </select>
      ) : null}
      {bands.map((b, i) => (
        <div key={i} className="band">
          <div className="band-head">
            <label className="check small"><input type="checkbox" checked={b.enabled} onChange={(e) => setBand(i, { enabled: e.target.checked })} />Band {i + 1}</label>
            {b.type === "time_constant" ? <span className="small muted">Standard curve</span> : (
              <select className="small" aria-label={"Band " + (i + 1) + " type"} value={b.type} onChange={(e) => setBand(i, { type: e.target.value as BandType })}>
                {BAND_TYPES.map((t) => <option key={t.v} value={t.v}>{t.label}</option>)}
              </select>
            )}
            <button className="btn icon-btn small danger" aria-label={"Remove band " + (i + 1)} title="Remove band" onClick={() => set({ ...p, bands: bands.filter((_, j) => j !== i) })}><Trash2 className="icon" /></button>
          </div>
          {b.type === "time_constant" ? null : <>
            <CommitSlider label="Freq" min={0} max={1000} step={1} value={toPos(b.freq)} format={(x) => hz(toHz(x)) + " Hz"} resetTo={toPos(1000)} onCommit={(x) => setBand(i, { freq: toHz(x) })} />
            {["peaking", "low_shelf", "high_shelf"].includes(b.type) ? <CommitSlider label="Gain" min={-24} max={24} step={0.5} value={b.gain_db} format={dbText} resetTo={0} onCommit={(x) => setBand(i, { gain_db: x })} /> : null}
            {["peaking", "notch", "bandpass"].includes(b.type) ? <CommitSlider label="Q" min={0.1} max={b.type === "notch" ? 50 : 18} step={0.1} value={b.q} format={(x) => x.toFixed(1)} resetTo={0.7} onCommit={(x) => setBand(i, { q: x })} /> : null}
            {["highpass", "lowpass"].includes(b.type) ? <CommitSlider label="Slope" min={1} max={8} step={1} value={b.order} format={(x) => x * 6 + " dB/oct"} resetTo={2} onCommit={(x) => setBand(i, { order: x })} /> : null}
          </>}
        </div>
      ))}
      {bands.length < 8 ? <button className="btn ghost small" onClick={() => set({ ...p, bands: [...bands, newBand()] })}><Plus className="icon" />Add band</button> : null}
      <CommitSlider label="Output" min={-24} max={24} step={0.5} value={p.output_gain_db ?? 0} format={dbText} resetTo={0} onCommit={(x) => set({ ...p, output_gain_db: x })} />
    </div>
  );
}

function GraphicEqEditor({ g, set }: { g: GraphicEq; set(g: GraphicEq): void }) {
  const labels = g.mode === "octave10" ? OCTAVE : THIRD;
  const r = g.range_db > 12 ? 24 : 12;
  return (
    <div className="eq">
      <div className="row-btns">
        <select className="small" aria-label="Bands" value={g.mode} onChange={(e) => set({ ...g, mode: e.target.value as GraphicEq["mode"], gains_db: [] })}>
          <option value="third_octave31">31 bands (1/3 octave)</option>
          <option value="octave10">10 bands (octave)</option>
        </select>
        <select className="small" aria-label="Fader range" value={r} onChange={(e) => set({ ...g, range_db: Number(e.target.value) })}>
          <option value={12}>±12 dB</option><option value={24}>±24 dB</option>
        </select>
        <button className="btn ghost small" onClick={() => set({ ...g, gains_db: labels.map(() => 0) })}>Flat</button>
      </div>
      {labels.map((l, i) => <CommitSlider key={l} className="geq" label={l + " Hz"} min={-r} max={r} step={0.5} value={g.gains_db?.[i] ?? 0} format={dbText} resetTo={0} onCommit={(x) => set({ ...g, gains_db: labels.map((_, j) => (j === i ? x : g.gains_db?.[j] ?? 0)) })} />)}
      <CommitSlider label="Output" min={-24} max={24} step={0.5} value={g.output_gain_db ?? 0} format={dbText} resetTo={0} onCommit={(x) => set({ ...g, output_gain_db: x })} />
    </div>
  );
}

function LimiterEditor({ l, set }: { l: Limiter; set(l: Limiter): void }) {
  return (
    <div className="eq">
      <CommitSlider label="Ceiling" min={-6} max={0} step={0.1} value={l.ceiling_dbtp} format={(x) => x.toFixed(1) + " dBTP"} resetTo={-1} onCommit={(x) => set({ ...l, ceiling_dbtp: x })} />
      <CommitSlider label="Input gain" min={0} max={24} step={0.5} value={l.input_gain_db} format={dbText} resetTo={0} onCommit={(x) => set({ ...l, input_gain_db: x })} />
      <CommitSlider label="Lookahead" min={1} max={10} step={0.5} value={l.lookahead_ms} format={(x) => x.toFixed(1) + " ms"} resetTo={5} onCommit={(x) => set({ ...l, lookahead_ms: x })} />
      <CommitSlider label="Release" min={10} max={1000} step={10} value={l.release_ms} format={(x) => Math.round(x) + " ms"} resetTo={80} onCommit={(x) => set({ ...l, release_ms: x })} />
    </div>
  );
}

const ms = (x: number) => (x < 10 ? x.toFixed(1) : Math.round(x).toString()) + " ms";

function GateEditor({ g, set }: { g: Gate; set(g: Gate): void }) {
  return (
    <div className="eq">
      <CommitSlider label="Opens at" min={-80} max={0} step={1} value={g.threshold_db} format={dbText} resetTo={-40} onCommit={(x) => set({ ...g, threshold_db: x, close_db: Math.min(g.close_db, x) })} />
      <CommitSlider label="Closes at" min={-80} max={g.threshold_db} step={1} value={g.close_db} format={dbText} resetTo={g.threshold_db - 6} onCommit={(x) => set({ ...g, close_db: x })} />
      <CommitSlider label="Reduce by" min={-80} max={0} step={1} value={g.range_db} format={dbText} resetTo={-80} onCommit={(x) => set({ ...g, range_db: x })} />
      <CommitSlider label="Expander" min={0} max={10} step={0.5} value={g.ratio} format={(x) => (x < 1.5 ? "Gate" : x.toFixed(1) + ":1")} resetTo={0} onCommit={(x) => set({ ...g, ratio: x < 1.5 ? 0 : x })} />
      <CommitSlider label="Attack" min={0.1} max={100} step={0.1} value={g.attack_ms} format={ms} resetTo={1} onCommit={(x) => set({ ...g, attack_ms: x })} />
      <CommitSlider label="Hold" min={0} max={2000} step={5} value={g.hold_ms} format={ms} resetTo={50} onCommit={(x) => set({ ...g, hold_ms: x })} />
      <CommitSlider label="Release" min={5} max={4000} step={5} value={g.release_ms} format={ms} resetTo={100} onCommit={(x) => set({ ...g, release_ms: x })} />
      <CommitSlider label="Look-ahead" min={0} max={20} step={0.5} value={g.lookahead_ms} format={ms} resetTo={3} onCommit={(x) => set({ ...g, lookahead_ms: x })} />
    </div>
  );
}

function CompressorEditor({ c, keys, set }: { c: Compressor; keys: Track[]; set(c: Compressor): void }) {
  return (
    <div className="eq">
      <CommitSlider label="Threshold" min={-60} max={0} step={0.5} value={c.threshold_db} format={dbText} resetTo={-18} onCommit={(x) => set({ ...c, threshold_db: x })} />
      <CommitSlider label="Ratio" min={1} max={21} step={0.5} value={c.ratio >= 100 ? 21 : c.ratio} format={(x) => (x > 20 ? "∞:1" : x.toFixed(1) + ":1")} resetTo={3} onCommit={(x) => set({ ...c, ratio: x > 20 ? 100 : x })} />
      <CommitSlider label="Knee" min={0} max={24} step={0.5} value={c.knee_db} format={dbText} resetTo={6} onCommit={(x) => set({ ...c, knee_db: x })} />
      <CommitSlider label="Attack" min={0.1} max={250} step={0.1} value={c.attack_ms} format={ms} resetTo={10} onCommit={(x) => set({ ...c, attack_ms: x })} />
      <CommitSlider label="Release" min={5} max={2500} step={5} value={c.release_ms} format={ms} resetTo={150} onCommit={(x) => set({ ...c, release_ms: x })} />
      <label className="check small"><input type="checkbox" checked={c.auto_makeup} onChange={(e) => set({ ...c, auto_makeup: e.target.checked })} />Automatic make-up gain</label>
      {c.auto_makeup ? null : <CommitSlider label="Make-up" min={-24} max={36} step={0.5} value={c.makeup_db} format={dbText} resetTo={0} onCommit={(x) => set({ ...c, makeup_db: x })} />}
      <CommitSlider label="Mix" min={0} max={100} step={1} value={Math.round(c.mix * 100)} format={(x) => x + "%"} resetTo={100} onCommit={(x) => set({ ...c, mix: x / 100 })} />
      <CommitSlider label="Look-ahead" min={0} max={10} step={0.5} value={c.lookahead_ms} format={ms} resetTo={0} onCommit={(x) => set({ ...c, lookahead_ms: x })} />
      <CommitSlider label="Detector" min={0} max={100} step={1} value={c.rms_ms} format={(x) => (x < 1 ? "Peak" : "RMS " + x + " ms")} resetTo={0} onCommit={(x) => set({ ...c, rms_ms: x < 1 ? 0 : x })} />
      <CommitSlider label="Sidechain filter" min={0} max={500} step={10} value={c.sc_hpf_hz ?? 0} format={(x) => (x < 20 ? "Off" : x + " Hz")} resetTo={0} onCommit={(x) => set({ ...c, sc_hpf_hz: x < 20 ? 0 : x })} />
      <label className="small" title="Let another track drive this compressor: put it on the music and pick the voice to duck under">Listen to{" "}
        <select className="small" value={c.sidechain ?? ""} onChange={(e) => set({ ...c, sidechain: e.target.value || null })}>
          <option value="">This sound</option>
          {keys.map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}
        </select>
      </label>
    </div>
  );
}
