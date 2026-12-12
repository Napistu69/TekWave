// Timeline geometry: frames <-> pixels, hit testing, snapping and the peak tile cache layout.
// All x/y values here are CSS pixels inside the timeline canvas.
import type { Clip, Edge, Project } from "./types";

export const RULER_H = 26;
export const EDGE_PX = 7;
export const FADE_HANDLE = 9;
export const TILE_COLS = 1024;
export const MIN_PPS = 2;
export const MAX_PPS = 48000;

export interface View { pxPerSec: number; scroll: number; rate: number; trackH: number }

export const frameToX = (f: number, v: View) => (f / v.rate - v.scroll) * v.pxPerSec;
export const xToFrame = (x: number, v: View) => Math.max(0, Math.round((x / v.pxPerSec + v.scroll) * v.rate));
export const trackTop = (i: number, v: View) => RULER_H + i * v.trackH;
export function trackAt(y: number, v: View, count: number): number {
  if (y < RULER_H) return -1;
  const i = Math.floor((y - RULER_H) / v.trackH);
  return i >= 0 && i < count ? i : -1;
}

export type Zone = "body" | "in" | "out" | "fade_in" | "fade_out";
export interface Hit { clip: Clip; zone: Zone; track: number }

export function fadeLen(p: Project, clip: string, edge: Edge): number {
  return p.fades.find((f) => f.clip === clip && f.edge === edge)?.len ?? 0;
}

/** What is under the pointer: fade handles first, then edges, then the clip body. */
export function hitTest(p: Project, x: number, y: number, v: View): Hit | null {
  const ti = trackAt(y, v, p.tracks.length);
  if (ti < 0) return null;
  const t = p.tracks[ti];
  const top = trackTop(ti, v);
  const clips = p.clips.filter((c) => c.track === t.id);
  for (let i = clips.length - 1; i >= 0; i--) {
    const c = clips[i];
    const x0 = frameToX(c.pos, v), x1 = frameToX(c.pos + c.len, v);
    if (x < x0 - 1 || x > x1 + 1) continue;
    if (y - top <= FADE_HANDLE + 4 && x1 - x0 > FADE_HANDLE * 4) {
      const fi = x0 + (fadeLen(p, c.id, "in") / v.rate) * v.pxPerSec;
      const fo = x1 - (fadeLen(p, c.id, "out") / v.rate) * v.pxPerSec;
      if (Math.abs(x - fi) <= FADE_HANDLE) return { clip: c, zone: "fade_in", track: ti };
      if (Math.abs(x - fo) <= FADE_HANDLE) return { clip: c, zone: "fade_out", track: ti };
    }
    const edge = Math.min(EDGE_PX, (x1 - x0) / 4);
    if (x - x0 <= edge) return { clip: c, zone: "in", track: ti };
    if (x1 - x <= edge) return { clip: c, zone: "out", track: ti };
    return { clip: c, zone: "body", track: ti };
  }
  return null;
}

/** Positions worth snapping to: 0, the playhead, markers and other clips' edges. */
export function snapTargets(p: Project, playhead: number, exclude: Set<string>): number[] {
  const out = [0, playhead];
  for (const m of p.markers) out.push(m.pos);
  for (const c of p.clips) if (!exclude.has(c.id)) out.push(c.pos, c.pos + c.len);
  return out;
}

/** The nearest target within tolPx, else the frame unchanged. */
export function snap(frame: number, targets: number[], v: View, tolPx = 8): number {
  const tol = (tolPx / v.pxPerSec) * v.rate;
  let best = frame, dist = tol;
  for (const t of targets) {
    const d = Math.abs(t - frame);
    if (d <= dist) { best = t; dist = d; }
  }
  return best;
}

/** Peak tiles: samples per column is a power of two at or below the zoom's frames-per-pixel. */
export function samplesPerColumn(framesPerDevicePx: number): number {
  if (!(framesPerDevicePx > 1)) return 1;
  return 2 ** Math.floor(Math.log2(framesPerDevicePx));
}

/** Tile indexes covering source frames [start, end) at spc samples per column. */
export function tilesFor(start: number, end: number, spc: number, cols = TILE_COLS): number[] {
  const span = spc * cols;
  const first = Math.floor(Math.max(0, start) / span);
  const last = Math.floor(Math.max(0, end - 1) / span);
  const out: number[] = [];
  for (let t = first; t <= last && out.length < 512; t++) out.push(t);
  return out;
}

/** Zoom by factor, keeping the time under anchorX in place. */
export function zoomAround(v: View, factor: number, anchorX: number): Pick<View, "pxPerSec" | "scroll"> {
  const pps = Math.min(MAX_PPS, Math.max(MIN_PPS, v.pxPerSec * factor));
  const t = anchorX / v.pxPerSec + v.scroll;
  return { pxPerSec: pps, scroll: Math.max(0, t - anchorX / pps) };
}

/** Zoom so lengthFrames fills widthPx (with a little room at the end). */
export function fitZoom(lengthFrames: number, rate: number, widthPx: number): Pick<View, "pxPerSec" | "scroll"> {
  const secs = Math.max(5, (lengthFrames / rate) * 1.05);
  return { pxPerSec: Math.min(MAX_PPS, Math.max(MIN_PPS, widthPx / secs)), scroll: 0 };
}

/** Ruler tick spacing in seconds: the smallest "nice" step at least minPx apart. */
export function tickStep(pxPerSec: number, minPx = 80): number {
  const steps = [0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800, 3600];
  return steps.find((s) => s * pxPerSec >= minPx) ?? 3600;
}

/** Ember spectrogram colours: black, ember, gold, white. 256 RGB entries. */
export function spectrumPalette(): Uint8ClampedArray {
  const stops: [number, [number, number, number]][] = [[0, [8, 4, 3]], [0.35, [92, 24, 14]], [0.6, [229, 87, 59]], [0.82, [217, 164, 65]], [1, [255, 248, 230]]];
  const out = new Uint8ClampedArray(256 * 3);
  for (let i = 0; i < 256; i++) {
    const t = i / 255;
    let k = 0;
    while (k < stops.length - 2 && t > stops[k + 1][0]) k++;
    const [t0, c0] = stops[k], [t1, c1] = stops[k + 1];
    const u = (t - t0) / (t1 - t0);
    for (let j = 0; j < 3; j++) out[i * 3 + j] = c0[j] + (c1[j] - c0[j]) * u;
  }
  return out;
}
