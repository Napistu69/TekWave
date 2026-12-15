import { useRef } from "react";
import { grFill, grText } from "../lib/format";

/** Gain-reduction meter: a bar growing from the right as gates, compressors and limiters turn
 * the sound down (0 to 24 dB), holding the deepest reading and easing back. */
export function GrMeter({ db, live }: { db: number; live: boolean }) {
  const shown = useRef(0);
  shown.current = live ? Math.max(db, shown.current * 0.85) : shown.current * 0.6;
  const v = shown.current < 0.05 ? 0 : shown.current;
  return (
    <div className="gr-meter" title={"Gain reduction: " + grText(v)} aria-label={"Gain reduction " + grText(v)}>
      <span className="meter-label">GR</span>
      <div className="gr-bar"><div className="gr-fill" style={{ width: (grFill(v) * 100).toFixed(1) + "%" }} /></div>
      <span className="gr-text">{grText(v)}</span>
    </div>
  );
}
