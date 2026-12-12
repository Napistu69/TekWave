import { useRef } from "react";
import { meterFill, toDb } from "../lib/format";
import type { Meter as M } from "../lib/types";

/** Stereo level meter (-60..0 dBFS) with falling peaks and a latching clip light. Click clears it. */
export function Meter({ label, m, live }: { label: string; m: M; live: boolean }) {
  const shown = useRef<[number, number]>([0, 0]);
  const clip = useRef(false);
  const s = shown.current;
  for (let i = 0; i < 2; i++) s[i] = live ? Math.max(m.peak[i], s[i] * 0.82) : s[i] * 0.6;
  if (m.clipped) clip.current = true;
  const peakDb = toDb(Math.max(s[0], s[1]));
  return (
    <div className="meter" title={label + ": " + (peakDb <= -90 ? "silent" : peakDb.toFixed(1) + " dBFS") + (clip.current ? " (clipped; click to clear)" : "")} onClick={() => { clip.current = false; }}>
      <span className="meter-label">{label}</span>
      <div className="meter-bars">
        {[0, 1].map((i) => (
          <div key={i} className="meter-bar"><div className="meter-fill" style={{ width: (meterFill(s[i]) * 100).toFixed(1) + "%" }} /><div className="meter-rms" style={{ width: (meterFill(m.rms[i]) * 100).toFixed(1) + "%" }} /></div>
        ))}
      </div>
      <span className={"clip-led" + (clip.current ? " on" : "")} aria-label={clip.current ? "Clipped" : "No clipping"} />
    </div>
  );
}
