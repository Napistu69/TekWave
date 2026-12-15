import { useRef } from "react";
import { grFill, grText } from "../lib/format";
import { nextGrShown } from "../lib/grMeter";

/** Gain-reduction meter: a bar growing from the right as gates, compressors and limiters turn
 * the sound down (0 to 24 dB), holding the deepest reading and easing back while playing, and 0 once playback stops. */
export function GrMeter({ db, live }: { db: number; live: boolean }) {
  const shown = useRef(0);
  shown.current = nextGrShown(shown.current, db, live);
  const v = shown.current;
  return (
    <div className="gr-meter" title={"Gain reduction: " + grText(v)} aria-label={"Gain reduction " + grText(v)}>
      <span className="meter-label">GR</span>
      <div className="gr-bar"><div className="gr-fill" style={{ width: (grFill(v) * 100).toFixed(1) + "%" }} /></div>
      <span className="gr-text">{grText(v)}</span>
    </div>
  );
}
