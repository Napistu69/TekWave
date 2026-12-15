// Level targets for export, and matching an export preset to one of them.
import type { ExportPreset } from "./types";

export interface LevelTarget { id: string; label: string; lufs: number | null; peak: number | null; rms: number | null; ceiling: number | null }
const t = (id: string, label: string, lufs: number | null, peak: number | null, rms: number | null = null, ceiling: number | null = null): LevelTarget => ({ id, label, lufs, peak, rms, ceiling });
export const LOUDNESS_TARGETS: LevelTarget[] = [
  t("none", "Leave as mixed", null, null),
  t("-16", "-16 LUFS (podcast)", -16, null),
  t("-14", "-14 LUFS (streaming)", -14, null),
  t("-23", "-23 LUFS (broadcast)", -23, null),
  t("rms-20", "-20 dB RMS, peaks under -3 dB (audiobook)", null, null, -20, -3),
  t("peak", "Peak at -1 dBFS", null, -1),
];

export const DITHERS: { id: "tpdf" | "shaped" | "none"; label: string; hint: string }[] = [
  { id: "tpdf", label: "Standard", hint: "Steady, very quiet hiss instead of rounding distortion" },
  { id: "shaped", label: "Noise-shaped", hint: "Moves the hiss up high where ears hear it least (best for 16-bit)" },
  { id: "none", label: "Off", hint: "Plain rounding (only for audio already at this bit depth)" },
];

/** The loudness target id a preset means, or null when none of the listed targets fits. */
export function targetFor(p: Partial<Pick<ExportPreset, "lufs" | "peakDb" | "rmsDb" | "ceilingDb">>): string | null {
  const x = LOUDNESS_TARGETS.find((x) => x.lufs === (p.lufs ?? null) && x.peak === (p.peakDb ?? null) && x.rms === (p.rmsDb ?? null) && x.ceiling === (p.ceilingDb ?? null));
  return x ? x.id : null;
}

/** True when the format is rounded to whole numbers (so dither matters). */
export const usesDither = (format: string) => /^(wav|flac)(16|24)$/.test(format);
