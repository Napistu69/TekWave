import { Play, Pause, Square, Circle, Repeat, Magnet, ZoomIn, ZoomOut, Maximize2, Flag, Scissors, Undo2, Redo2, Gauge } from "lucide-react";
import { Meter } from "./Meter";
import { liveLufsText, lufsText, rateLabel, timecode } from "../lib/format";
import type { DeviceList, TransportState } from "../lib/types";

export interface TransportProps {
  t: TransportState;
  rate: number;
  devices: DeviceList | null;
  inputDevice: string;
  outputDevice: string;
  snap: boolean;
  lufs: number | null;
  canUndo: boolean;
  canRedo: boolean;
  undoLabel: string | null;
  redoLabel: string | null;
  on: {
    play(): void; stop(): void; record(): void; loop(): void; snap(): void; zoomIn(): void; zoomOut(): void; fit(): void; marker(): void; split(): void;
    undo(): void; redo(): void; measure(): void; input(name: string): void; output(name: string): void;
  };
}

/** Transport and master strip: play, record, loop, timecode, devices, meters and loudness. */
export function Transport({ t, rate, devices, inputDevice, outputDevice, snap, lufs, canUndo, canRedo, undoLabel, redoLabel, on }: TransportProps) {
  const live = t.playing || t.recording;
  return (
    <div className="transport glass">
      <div className="tp-group">
        <button className={"tp-btn play" + (t.playing && !t.recording ? " on" : "")} title={t.playing ? "Pause (Space)" : "Play (Space)"} aria-label={t.playing ? "Pause" : "Play"} onClick={on.play}>
          {t.playing ? <Pause className="icon" /> : <Play className="icon" />}
        </button>
        <button className="tp-btn" title="Stop (back to the start or loop start)" aria-label="Stop" onClick={on.stop}><Square className="icon" /></button>
        <button className={"tp-btn rec" + (t.recording ? " on" : "")} title={t.recording ? "Stop recording (R)" : "Record onto the armed track (R)"} aria-label={t.recording ? "Stop recording" : "Record"} onClick={on.record}><Circle className="icon" /></button>
        <button className={"tp-btn" + (t.loopOn ? " on" : "")} title="Loop (L). Drag across the ruler to set the loop." aria-label="Loop" aria-pressed={t.loopOn} onClick={on.loop}><Repeat className="icon" /></button>
      </div>
      <div className="timecode" title="Playhead position (minutes:seconds.milliseconds)">{timecode(t.position, rate)}</div>
      <span className="badge" title="Project sample rate">{rateLabel(rate)}</span>
      <div className="tp-group">
        <button className="icon-btn" title={undoLabel ? "Undo " + undoLabel + " (Ctrl+Z)" : "Undo (Ctrl+Z)"} aria-label="Undo" disabled={!canUndo} onClick={on.undo}><Undo2 className="icon" /></button>
        <button className="icon-btn" title={redoLabel ? "Redo " + redoLabel + " (Ctrl+Y)" : "Redo (Ctrl+Y)"} aria-label="Redo" disabled={!canRedo} onClick={on.redo}><Redo2 className="icon" /></button>
        <button className="icon-btn" title="Split at playhead (S)" aria-label="Split at playhead" onClick={on.split}><Scissors className="icon" /></button>
        <button className="icon-btn" title="Add marker at playhead (M). Double-click a marker on the ruler to remove it." aria-label="Add marker" onClick={on.marker}><Flag className="icon" /></button>
        <button className={"icon-btn" + (snap ? " on" : "")} title="Snap to clip edges, markers and the playhead" aria-label="Snap" aria-pressed={snap} onClick={on.snap}><Magnet className="icon" /></button>
        <button className="icon-btn" title="Zoom out (-)" aria-label="Zoom out" onClick={on.zoomOut}><ZoomOut className="icon" /></button>
        <button className="icon-btn" title="Zoom in (+)" aria-label="Zoom in" onClick={on.zoomIn}><ZoomIn className="icon" /></button>
        <button className="icon-btn" title="Fit the whole project (F)" aria-label="Fit" onClick={on.fit}><Maximize2 className="icon" /></button>
      </div>
      <div className="tp-fill" />
      <div className="tp-devices">
        <label className="dev" title="Microphone or input used for recording">
          <span>In</span>
          <select value={inputDevice} onChange={(e) => on.input(e.target.value)} aria-label="Input device">
            <option value="">System default</option>
            {devices?.inputs.map((d) => <option key={d.name} value={d.name}>{d.name}</option>)}
          </select>
        </label>
        <label className="dev" title="Speakers or headphones used for playback">
          <span>Out</span>
          <select value={outputDevice} onChange={(e) => on.output(e.target.value)} aria-label="Output device">
            <option value="">System default</option>
            {devices?.outputs.map((d) => <option key={d.name} value={d.name}>{d.name}</option>)}
          </select>
        </label>
      </div>
      <div className="meters">
        <Meter label="In" m={t.input} live={t.recording} />
        <Meter label="Master" m={t.master} live={live} />
      </div>
      {live ? <span className="lufs live" title="Live loudness while playing: M = last 0.4 s (momentary), S = last 3 s (short-term)">{liveLufsText(t.master.lufsMomentary, t.master.lufsShort)}</span> : null}
      <button className="lufs" title="Integrated loudness of the whole mix (click to measure)" onClick={on.measure}><Gauge className="icon" />{lufsText(lufs)}</button>
    </div>
  );
}
