import { useEffect, useState } from "react";

/** A range slider that previews while dragging and commits once on release (one undo step). */
export function CommitSlider({ value, min, max, step, onCommit, label, format, className, resetTo }: {
  value: number; min: number; max: number; step: number; onCommit(v: number): void; label: string; format?(v: number): string; className?: string; resetTo?: number;
}) {
  const [v, setV] = useState(value);
  const [dragging, setDragging] = useState(false);
  useEffect(() => { if (!dragging) setV(value); }, [value, dragging]);
  const commit = (x: number) => { setDragging(false); if (x !== value) onCommit(x); };
  return (
    <label className={"cslider " + (className ?? "")} title={label + ": " + (format ? format(v) : v) + (resetTo !== undefined ? " (double-click to reset)" : "")}>
      <span className="cs-label">{label}</span>
      <input type="range" min={min} max={max} step={step} value={v} aria-label={label}
        onChange={(e) => { setDragging(true); setV(Number(e.target.value)); }}
        onPointerUp={(e) => commit(Number((e.target as HTMLInputElement).value))}
        onKeyUp={(e) => commit(Number((e.target as HTMLInputElement).value))}
        onBlur={() => { if (dragging) commit(v); }}
        onDoubleClick={() => { if (resetTo !== undefined) { setV(resetTo); commit(resetTo); } }} />
      <span className="cs-num num">{format ? format(v) : v}</span>
    </label>
  );
}
