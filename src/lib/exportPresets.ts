// Level targets for export, and matching an export preset to one of them.
import type { ExportPreset } from "./types";

export const LOUDNESS_TARGETS: { id: string; label: string; lufs: number | null; peak: number | null }[] = [
  { id: "none", label: "Leave as mixed", lufs: null, peak: null },
  { id: "-16", label: "-16 LUFS (podcast)", lufs: -16, peak: null },
  { id: "-14", label: "-14 LUFS (streaming)", lufs: -14, peak: null },
  { id: "-23", label: "-23 LUFS (broadcast)", lufs: -23, peak: null },
  { id: "peak", label: "Peak at -1 dBFS", lufs: null, peak: -1 },
];

export const DITHERS: { id: "tpdf" | "shaped" | "none"; label: string; hint: string }[] = [
  { id: "tpdf", label: "Standard", hint: "Steady, very quiet hiss instead of rounding distortion" },
  { id: "shaped", label: "Noise-shaped", hint: "Moves the hiss up high where ears hear it least (best for 16-bit)" },
  { id: "none", label: "Off", hint: "Plain rounding (only for audio already at this bit depth)" },
];

/** The loudness target id a preset means, or null when none of the listed targets fits. */
export function targetFor(p: Pick<ExportPreset, "lufs" | "peakDb">): string | null {
  const t = LOUDNESS_TARGETS.find((x) => x.lufs === (p.lufs ?? null) && x.peak === (p.peakDb ?? null));
  return t ? t.id : null;
}

/** True when the format is rounded to whole numbers (so dither matters). */
export const usesDither = (format: string) => /^(wav|flac)(16|24)$/.test(format);
