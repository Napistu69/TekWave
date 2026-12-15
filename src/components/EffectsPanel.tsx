import { useState } from "react";
import { SlidersHorizontal, Wand2, ArrowLeftRight, VolumeX, TrendingUp, TrendingDown, Copy, Trash2 } from "lucide-react";
import { CommitSlider } from "./CommitSlider";
import { dbText, seconds } from "../lib/format";
import { InsertChain, type EqPreset } from "./InsertChain";
import type { ClipFx, Edit, Eq3, GainReduction, Project } from "../lib/types";

export const DEFAULT_EQ: Eq3 = { low_freq: 120, low_gain_db: 0, mid_freq: 1000, mid_gain_db: 0, mid_q: 0.9, high_freq: 8000, high_gain_db: 0 };
export const NORMALIZE_PRESETS: { label: string; hint: string; fx: ClipFx }[] = [
  { label: "-16 LUFS", hint: "Podcasts", fx: { kind: "normalize_lufs", lufs: -16 } },
  { label: "-14 LUFS", hint: "Streaming music", fx: { kind: "normalize_lufs", lufs: -14 } },
  { label: "-23 LUFS", hint: "Broadcast (EBU R128)", fx: { kind: "normalize_lufs", lufs: -23 } },
  { label: "-20 dB RMS", hint: "Audiobooks (ACX wants -23 to -18 dB RMS)", fx: { kind: "normalize_rms", db: -20 } },
  { label: "-1 dBFS", hint: "Peak", fx: { kind: "normalize_peak", db: -1 } },
];

/** Effects and master: the selected track's effects chain, the master chain and gain, clip tools. */
export function EffectsPanel({ p, selection, selTrack, ripple, presets, gr = [], playing = false, closeGap = true, onCloseGap = () => {}, onEdit, onFx }: {
  p: Project; selection: string[]; selTrack: string | null; ripple: boolean; presets: EqPreset[]; gr?: GainReduction[]; playing?: boolean;
  /** The saved "Close the gap" choice (Settings), and how to change it. */
  closeGap?: boolean; onCloseGap?(v: boolean): void; onEdit(e: Edit): void; onFx(fx: ClipFx, label: string): void;
}) {
  const grOf = (target: string) => ({ db: gr.find((g) => g.target === target)?.db ?? 0, live: playing });
  const track = p.tracks.find((t) => t.id === selTrack) ?? null;
  const clips = p.clips.filter((c) => selection.includes(c.id));
  const first = clips[0];
  const half = Math.round(p.sample_rate / 2);
  const voices = p.tracks.filter((t) => !clips.some((c) => c.track === t.id));
  const [voice, setVoice] = useState("");
  const [speed, setSpeed] = useState(100);
  const [pitch, setPitch] = useState(0);
  const duckUnder = voices.find((t) => t.id === voice) ?? voices[0];
  return (
    <aside className="fx-panel glass">
      <section>
        <h3><SlidersHorizontal className="icon" />Effects: {track ? track.name : "pick a track"}</h3>
        {track ? <InsertChain target={track.id} inserts={track.inserts ?? []} master={false} presets={presets} tracks={p.tracks} gr={grOf(track.id)} onEdit={onEdit} /> : <p className="hint">Click a track to shape its sound.</p>}
      </section>
      <section>
        <h3><SlidersHorizontal className="icon" />Master</h3>
        <CommitSlider label="Gain" min={-24} max={12} step={0.5} value={p.master.gain_db} format={(x) => dbText(x)} resetTo={0} onCommit={(x) => onEdit({ op: "set_master_gain", gain_db: x })} />
        <InsertChain target="master" inserts={p.master.inserts ?? []} master presets={presets} tracks={p.tracks} gr={grOf("master")} onEdit={onEdit} />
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
              <button className="btn ghost small" title="Reduce steady background noise behind speech (RNNoise; makes a new audio file)" onClick={() => onFx({ kind: "denoise", mix: 1 }, "Noise reduced")}>Reduce noise</button>
              <button className="btn ghost small" title={"Shorten pauses longer than half a second (quieter than -50 dB) to 0.2 s" + (closeGap ? "; later clips on the track move up" : "; later clips stay put")} onClick={() => onFx({ kind: "truncate_silence", threshold_db: -50, min_ms: 500, keep_ms: 200, ripple: closeGap }, "Pauses shortened")}>Shorten pauses</button>
              <label className="check small" title="Move later clips on the same track up so no gap is left"><input type="checkbox" checked={closeGap} onChange={(e) => onCloseGap(e.target.checked)} />Close the gap</label>
              <button className="btn ghost small" title="Centre the waveform on zero (removes DC offset)" onClick={() => onFx({ kind: "remove_dc" }, "DC removed")}>Remove DC</button>
              <button className="btn ghost small" title="Flip the waveform upside down (polarity)" onClick={() => onFx({ kind: "invert" }, "Inverted")}>Invert</button>
              <button className="btn ghost small" title="Copy the clip right after itself (Ctrl+D)" onClick={() => onEdit({ op: "duplicate_clips", clips: clips.map((c) => c.id) })}><Copy className="icon" />Duplicate</button>
              <button className="btn ghost small danger" title={ripple ? "Delete and close the gap (Del)" : "Delete (Del). Shift+Del closes the gap."} onClick={() => onEdit({ op: "delete_clips", clips: clips.map((c) => c.id), ripple })}><Trash2 className="icon" />Delete</button>
            </div>
            <h4>Speed and pitch</h4>
            <div className="fx-grid">
              <label className="small" title="100% is normal speed; 50% is half speed (twice as long)">Speed <input type="number" className="small" min={25} max={400} step={5} value={speed} onChange={(e) => setSpeed(Number(e.target.value) || 100)} />%</label>
              <label className="small" title="Semitones up or down; 12 is one octave">Pitch <input type="number" className="small" min={-24} max={24} step={1} value={pitch} onChange={(e) => setPitch(Number(e.target.value) || 0)} /></label>
              <button className="btn ghost small" disabled={speed === 100 && pitch === 0} title={"Change speed and pitch separately (makes a new audio file)" + (closeGap ? "; later clips on the track move with the new end" : "")} onClick={() => onFx({ kind: "stretch", tempo: Math.min(400, Math.max(25, speed)) / 100, semitones: Math.min(24, Math.max(-24, pitch)), ripple: closeGap }, "Speed " + speed + "%, pitch " + (pitch > 0 ? "+" : "") + pitch)}>Apply</button>
            </div>
            {duckUnder && (
              <>
                <h4>Auto duck</h4>
                <div className="fx-grid">
                  <select className="small" title="The track with the voice" value={duckUnder.id} onChange={(e) => setVoice(e.target.value)}>
                    {voices.map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}
                  </select>
                  <button className="btn ghost small" title={"Lower this clip by 12 dB wherever " + duckUnder.name + " is talking, easing down over half a second (makes a new audio file)"} onClick={() => onFx({ kind: "auto_duck", control_track: duckUnder.id, duck_db: -12, threshold_db: -30, fade_down_ms: 500, fade_up_ms: 500, min_pause_ms: 1000 }, "Ducked under " + duckUnder.name)}>Duck under voice</button>
                </div>
              </>
            )}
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

