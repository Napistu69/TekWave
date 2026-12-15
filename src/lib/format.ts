/** MM:SS.mmm (hours roll into minutes, so 75 minutes reads 75:00.000). */
export function timecode(frames: number, rate: number): string {
  if (!(rate > 0) || !Number.isFinite(frames) || frames < 0) frames = 0;
  const totalMs = Math.floor((frames / (rate || 48000)) * 1000);
  const m = Math.floor(totalMs / 60000);
  const s = Math.floor((totalMs % 60000) / 1000);
  const ms = totalMs % 1000;
  return String(m).padStart(2, "0") + ":" + String(s).padStart(2, "0") + "." + String(ms).padStart(3, "0");
}

export function seconds(frames: number, rate: number): string {
  const s = frames / rate;
  return s < 10 ? s.toFixed(2) + " s" : s < 60 ? s.toFixed(1) + " s" : timecode(frames, rate);
}

export function rateLabel(rate: number): string {
  return (rate / 1000).toLocaleString("en-US", { maximumFractionDigits: 1 }) + " kHz";
}

/** Linear amplitude to dBFS, floored at -90. */
export function toDb(x: number): number {
  return x > 0.0000316 ? 20 * Math.log10(x) : -90;
}

export function dbText(db: number | null | undefined, unit = "dB"): string {
  if (db == null || !Number.isFinite(db) || db <= -90) return "-inf " + unit;
  return (db > 0 ? "+" : "") + db.toFixed(1) + " " + unit;
}

export function lufsText(l: number | null | undefined): string {
  return l == null || !Number.isFinite(l) ? "-- LUFS" : l.toFixed(1) + " LUFS";
}

/** The live loudness readout: momentary and short-term, dashes until each has a reading. */
export function liveLufsText(m: number | null | undefined, s: number | null | undefined): string {
  const f = (v: number | null | undefined) => (v == null || !Number.isFinite(v) ? "--" : v.toFixed(1));
  return "M " + f(m) + "  S " + f(s) + " LUFS";
}

/** Gain-reduction meter: how much of the 0..24 dB scale to fill (from the right). */
export function grFill(db: number): number {
  return Number.isFinite(db) ? Math.min(1, Math.max(0, db / 24)) : 0;
}

/** Gain-reduction readout, e.g. "-3.2 dB"; "0 dB" when nothing is turned down. */
export function grText(db: number): string {
  return !Number.isFinite(db) || db < 0.05 ? "0 dB" : "-" + db.toFixed(1) + " dB";
}

/** Meter fill 0..1 over a -60..0 dB scale. */
export function meterFill(peak: number): number {
  const db = toDb(peak);
  return Math.max(0, Math.min(1, (db + 60) / 60));
}

export function fileName(p: string | null | undefined): string {
  if (!p) return "";
  const parts = p.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? p;
}

export function errText(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  try { return JSON.stringify(e); } catch { return String(e); }
}
