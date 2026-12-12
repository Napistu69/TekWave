import { SlidersHorizontal, Wand2, ArrowLeftRight, VolumeX, TrendingUp, TrendingDown, Copy, Trash2 } from "lucide-react";
import { CommitSlider } from "./CommitSlider";
import { dbText, seconds } from "../lib/format";
import type { ClipFx, Edit, Eq3, Project } from "../lib/types";

export const DEFAULT_EQ: Eq3 = { low_freq: 120, low_gain_db: 0, mid_freq: 1000, mid_gain_db: 0, mid_q: 0.9, high_freq: 8000, high_gain_db: 0 };
export const NORMALIZE_PRESETS: { label: string; hint: string; fx: ClipFx }[] = [
  { label: "-16 LUFS", hint: "Podcasts", fx: { kind: "normalize_lufs", lufs: -16 } },
  { label: "-14 LUFS", hint: "Streaming music", fx: { kind: "normalize_lufs", lufs: -14 } },
  { label: "-23 LUFS", hint: "Broadcast (EBU R128)", fx: { kind: "normalize_lufs", lufs: -23 } },
  { label: "-1 dBFS", hint: "Peak", fx: { kind: "normalize_peak", db: -1 } },
];

/** Effects and master: the selected track's (or master) 3-band EQ, clip tools and master gain. */
export function EffectsPanel({ p, selection, selTrack, ripple, onEdit, onFx }: {
  p: Project; selection: string[]; selTrack: string | null; ripple: boolean; onEdit(e: Edit): void; onFx(fx: ClipFx, label: string): void;
}) {
  const track = p.tracks.find((t) => t.id === selTrack) ?? null;
  const clips = p.clips.filter((c) => selection.includes(c.id));
  const first = clips[0];
  const half = Math.round(p.sample_rate / 2);
  return (
    <aside className="fx-panel glass">
      <section>
        <h3><SlidersHorizontal className="icon" />EQ: {track ? track.name : "pick a track"}</h3>
        {track ? <EqBlock p={p} target={track.id} onEdit={onEdit} /> : <p className="hint">Click a track to shape its sound.</p>}
      </section>
      <section>
        <h3><SlidersHorizontal className="icon" />Master</h3>
        <CommitSlider label="Gain" min={-24} max={12} step={0.5} value={p.master.gain_db} format={(x) => dbText(x)} resetTo={0} onCommit={(x) => onEdit({ op: "set_master_gain", gain_db: x })} />
        <EqBlock p={p} target="master" onEdit={onEdit} />
      </section>
      <section>
        <h3><Wand2 className="icon" />Clip{clips.length > 1 ? "s (" + clips.length + ")" : ""}</h3>
        {first ? (
          <>
            <p className="hint ellipsis" title={first.name}>{first.name} · {seconds(first.len, p.sample_rate)}</p>
            <CommitSlider label="Gain" min={-30} max={18} step={0.5} value={first.gain_db} format={(x) => dbText(x)} resetTo={0} onCommit={(x) => onEdit({ op: "set_clip_gain", clips: clips.map((c) => c.id), gain_db: x })} />
            <div className="fx-grid">
              <button className="btn ghost small" title="Fade in over half a second (drag the small top-left handle for any length)" onClick={() => onEdit({ op: "batch", label: "Fade in", edits: clips.map((c) => ({ op: "set_fade", clip: c.id, edge: "in", len: Math.min(half, c.len), curve: "equal_power" })) })}><TrendingUp className="icon" />Fade in</button>
              <button className="btn ghost small" title="Fade out over half a second" onClick={() => onEdit({ op: "batch", label: "Fade out", edits: clips.map((c) => ({ op: "set_fade", clip: c.id, edge: "out", len: Math.min(half, c.len), curve: "equal_power" })) })}><TrendingDown className="icon" />Fade out</button>
              <button className="btn ghost small" title="Play the clip backwards (makes a new audio file; the original stays)" onClick={() => onFx({ kind: "reverse" }, "Reversed")}><ArrowLeftRight className="icon" />Reverse</button>
              <button className="btn ghost small" title="Make the clip silent (makes a new audio file)" onClick={() => onFx({ kind: "silence" }, "Silenced")}><VolumeX className="icon" />Silence</button>
              <button className="btn ghost small" title="Copy the clip right after itself (Ctrl+D)" onClick={() => onEdit({ op: "duplicate_clips", clips: clips.map((c) => c.id) })}><Copy className="icon" />Duplicate</button>
              <button className="btn ghost small danger" title={ripple ? "Delete and close the gap (Del)" : "Delete (Del). Shift+Del closes the gap."} onClick={() => onEdit({ op: "delete_clips", clips: clips.map((c) => c.id), ripple })}><Trash2 className="icon" />Delete</button>
            </div>
            <h4>Normalize</h4>
            <div className="fx-grid">
              {NORMALIZE_PRESETS.map((n) => <button key={n.label} className="btn ghost small" title={n.hint} onClick={() => onFx(n.fx, "Normalized to " + n.label)}>{n.label}</button>)}
            </div>
          </>
        ) : <p className="hint">Click a clip to select it (Shift+click for more).</p>}
      </section>
    </aside>
  );
}

function EqBlock({ p, target, onEdit }: { p: Project; target: string; onEdit(e: Edit): void }) {
  const fx = p.effects.find((e) => e.target === target);
  const eq = fx?.params ?? DEFAULT_EQ;
  const enabled = fx?.enabled ?? false;
  const set = (patch: Partial<Eq3>, on = true) => onEdit({ op: "set_effect", target, enabled: on, params: { ...eq, ...patch } });
  return (
    <div className="eq">
      <label className="check small"><input type="checkbox" checked={enabled} onChange={(e) => set({}, e.target.checked)} />EQ on</label>
      <CommitSlider label={"Low " + Math.round(eq.low_freq) + " Hz"} min={-24} max={24} step={0.5} value={eq.low_gain_db} format={(x) => dbText(x)} resetTo={0} onCommit={(x) => set({ low_gain_db: x })} />
      <CommitSlider label={"Mid " + (eq.mid_freq >= 1000 ? (eq.mid_freq / 1000).toFixed(1) + " kHz" : Math.round(eq.mid_freq) + " Hz")} min={-24} max={24} step={0.5} value={eq.mid_gain_db} format={(x) => dbText(x)} resetTo={0} onCommit={(x) => set({ mid_gain_db: x })} />
      <CommitSlider label="Mid freq" min={100} max={10000} step={50} value={eq.mid_freq} format={(x) => (x >= 1000 ? (x / 1000).toFixed(1) + "k" : String(Math.round(x)))} resetTo={1000} onCommit={(x) => set({ mid_freq: x })} />
      <CommitSlider label={"High " + (eq.high_freq / 1000).toFixed(0) + " kHz"} min={-24} max={24} step={0.5} value={eq.high_gain_db} format={(x) => dbText(x)} resetTo={0} onCommit={(x) => set({ high_gain_db: x })} />
    </div>
  );
}
