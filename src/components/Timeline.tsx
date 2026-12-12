import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { AudioWaveform, Plus, Trash2, Mic, BarChart3 } from "lucide-react";
import { api, unpackSpectrogram } from "../lib/api";
import { dbText, errText } from "../lib/format";
import { CommitSlider } from "./CommitSlider";
import {
  FADE_HANDLE, RULER_H, TILE_COLS, fadeLen, frameToX, hitTest, samplesPerColumn, snap, snapTargets, spectrumPalette, tickStep, tilesFor, trackAt, trackTop, xToFrame,
  type Hit, type View,
} from "../lib/timeline";
import type { Clip, Edit, Project, ProjectView, Track } from "../lib/types";

// ---- Tile caches (shared by every render; keyed by audio hash so reopened projects never mix up) ----
type PeakTile = Float32Array;
const peakCache = new Map<string, PeakTile | "pending" | "error">();
const specCache = new Map<string, HTMLCanvasElement | "pending" | "error">();
const SPEC_COLS = 256;
const SPEC_ROWS = 96;
const PALETTE = spectrumPalette();
function trimCache<T>(m: Map<string, T>, max: number) {
  while (m.size > max) { const k = m.keys().next().value; if (k === undefined) break; m.delete(k); }
}

export interface Zoom { pxPerSec: number; scroll: number }
interface Props {
  view: ProjectView;
  selection: string[];
  onSelect(ids: string[]): void;
  selTrack: string | null;
  onSelectTrack(id: string): void;
  playhead: number;
  loop: { on: boolean; start: number; end: number };
  zoom: Zoom;
  onZoom(z: Zoom): void;
  snapOn: boolean;
  trackH: number;
  onEdit(e: Edit): Promise<unknown>;
  onSeek(frame: number): void;
  onLoop(start: number, end: number): void;
  onError(msg: string): void;
}

type Drag =
  | { kind: "move"; hit: Hit; x0: number; y0: number; ids: string[]; delta: number; trackOffset: number; moved: boolean; shift: boolean }
  | { kind: "trim"; hit: Hit; x0: number; to: number; moved: boolean }
  | { kind: "fade"; hit: Hit; x0: number; len: number; moved: boolean }
  | { kind: "ruler"; x0: number; f0: number; f1: number; moved: boolean }
  | { kind: "lane"; x0: number; moved: boolean };

/** The local preview of a drag, drawn before the edit is sent. */
function previewProject(p: Project, d: Drag | null): Project {
  if (!d) return p;
  if (d.kind === "move" && d.moved) {
    const set = new Set(d.ids);
    return { ...p, clips: p.clips.map((c) => {
      if (!set.has(c.id)) return c;
      const ti = p.tracks.findIndex((t) => t.id === c.track) + d.trackOffset;
      return { ...c, pos: Math.max(0, c.pos + d.delta), track: p.tracks[Math.max(0, Math.min(p.tracks.length - 1, ti))].id };
    }) };
  }
  if (d.kind === "trim" && d.moved) {
    const c = d.hit.clip;
    return { ...p, clips: p.clips.map((x) => {
      if (x.id !== c.id) return x;
      if (d.hit.zone === "in") { const delta = d.to - c.pos; return { ...x, pos: d.to, src_start: c.src_start + delta, len: c.len - delta }; }
      return { ...x, len: d.to - c.pos };
    }) };
  }
  if (d.kind === "fade" && d.moved) {
    const edge = d.hit.zone === "fade_in" ? "in" : "out";
    const rest = p.fades.filter((f) => !(f.clip === d.hit.clip.id && f.edge === edge));
    return { ...p, fades: d.len > 0 ? [...rest, { clip: d.hit.clip.id, edge, len: d.len, curve: "equal_power" }] : rest };
  }
  return p;
}

function assetFramesAt(p: Project, asset: string): number {
  const a = p.assets[asset];
  return a ? Math.round((a.frames * p.sample_rate) / a.rate) : 0;
}

export function Timeline(props: Props) {
  const { view, selection, playhead, zoom, trackH, snapOn } = props;
  const p = view.project;
  const wrapRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [width, setWidth] = useState(800);
  const [, setTick] = useState(0);
  const drag = useRef<Drag | null>(null);
  const [dragGen, setDragGen] = useState(0);
  const loaded = new Set(view.loaded);
  const v: View = { pxPerSec: zoom.pxPerSec, scroll: zoom.scroll, rate: p.sample_rate, trackH };
  const height = RULER_H + Math.max(1, p.tracks.length) * trackH + 8;
  const propsRef = useRef(props);
  propsRef.current = props;

  useLayoutEffect(() => {
    const el = wrapRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setWidth(Math.max(200, Math.floor(el.clientWidth))));
    ro.observe(el);
    setWidth(Math.max(200, Math.floor(el.clientWidth)));
    return () => ro.disconnect();
  }, []);

  const bump = useCallback(() => setTick((t) => t + 1), []);

  // Ctrl+wheel zooms round the pointer; Shift+wheel (or a sideways wheel) scrolls in time.
  useEffect(() => {
    const el = canvasRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      const pr = propsRef.current;
      const r = el.getBoundingClientRect();
      const x = e.clientX - r.left;
      if (e.ctrlKey || e.metaKey) {
        e.preventDefault();
        const f = Math.exp(-e.deltaY * 0.0022);
        const pps = Math.min(48000, Math.max(2, pr.zoom.pxPerSec * f));
        const t = x / pr.zoom.pxPerSec + pr.zoom.scroll;
        pr.onZoom({ pxPerSec: pps, scroll: Math.max(0, t - x / pps) });
      } else if (e.shiftKey || Math.abs(e.deltaX) > Math.abs(e.deltaY)) {
        e.preventDefault();
        const d = (e.shiftKey ? e.deltaY : e.deltaX) / pr.zoom.pxPerSec;
        pr.onZoom({ ...pr.zoom, scroll: Math.max(0, pr.zoom.scroll + d) });
      }
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, []);

  // ---- Data: request any missing peak or spectrogram tiles for what is on screen ----
  const dpr = typeof window !== "undefined" ? window.devicePixelRatio || 1 : 1;
  const framesPerDevPx = p.sample_rate / (zoom.pxPerSec * dpr);
  const spc = samplesPerColumn(framesPerDevPx);
  const specSpc = Math.max(spc, 64);

  function visibleSrc(c: Clip): [number, number] | null {
    const x0 = frameToX(c.pos, v), x1 = frameToX(c.pos + c.len, v);
    if (x1 < 0 || x0 > width) return null;
    const fa = Math.max(c.pos, xToFrame(0, v)), fb = Math.min(c.pos + c.len, xToFrame(width, v) + 1);
    return [c.src_start + (fa - c.pos), c.src_start + (fb - c.pos)];
  }

  useEffect(() => {
    for (const c of p.clips) {
      if (!loaded.has(c.asset)) continue;
      const a = p.assets[c.asset];
      const t = p.tracks.find((x) => x.id === c.track);
      const range = visibleSrc(c);
      if (!a || !t || !range) continue;
      const frames = assetFramesAt(p, c.asset);
      if (t.view === "spectrogram") {
        for (const ti of tilesFor(range[0], range[1], specSpc, SPEC_COLS)) {
          const key = a.hash + "|" + specSpc + "|" + ti;
          if (specCache.has(key)) continue;
          const start = ti * specSpc * SPEC_COLS;
          const end = Math.min(frames, start + specSpc * SPEC_COLS);
          if (end <= start) continue;
          const cols = Math.max(1, Math.ceil((end - start) / specSpc));
          specCache.set(key, "pending");
          api.spectrogram(c.asset, start, end, cols, SPEC_ROWS).then((buf) => {
            const s = unpackSpectrogram(buf);
            const cv = document.createElement("canvas");
            cv.width = s.columns; cv.height = s.rows;
            const ctx = cv.getContext("2d");
            if (ctx) {
              const img = ctx.createImageData(s.columns, s.rows);
              for (let i = 0; i < s.data.length; i++) {
                const k = s.data[i] * 3;
                img.data[i * 4] = PALETTE[k]; img.data[i * 4 + 1] = PALETTE[k + 1]; img.data[i * 4 + 2] = PALETTE[k + 2]; img.data[i * 4 + 3] = 255;
              }
              ctx.putImageData(img, 0, 0);
            }
            specCache.set(key, cv);
            trimCache(specCache, 600);
            bump();
          }).catch(() => specCache.set(key, "error"));
        }
      } else {
        const chans = Math.min(2, a.channels);
        for (let ch = 0; ch < chans; ch++) {
          for (const ti of tilesFor(range[0], range[1], spc)) {
            const key = a.hash + "|" + ch + "|" + spc + "|" + ti;
            if (peakCache.has(key)) continue;
            const start = ti * spc * TILE_COLS;
            const end = Math.min(frames, start + spc * TILE_COLS);
            if (end <= start) continue;
            const cols = Math.max(1, Math.ceil((end - start) / spc));
            peakCache.set(key, "pending");
            api.peaks(c.asset, ch, start, end, cols).then((arr) => {
              peakCache.set(key, Float32Array.from(arr));
              trimCache(peakCache, 4000);
              bump();
            }).catch(() => peakCache.set(key, "error"));
          }
        }
      }
    }
  });

  // ---- Drawing ----
  useEffect(() => {
    const cv = canvasRef.current;
    if (!cv) return;
    const W = Math.round(width * dpr), H = Math.round(height * dpr);
    if (cv.width !== W) cv.width = W;
    if (cv.height !== H) cv.height = H;
    const ctx = cv.getContext("2d");
    if (!ctx) return;
    const css = getComputedStyle(document.documentElement);
    const col = (n: string, d: string) => css.getPropertyValue(n).trim() || d;
    const text = col("--text", "#f7ebdf"), muted = col("--muted", "#cdb9a8"), accent2 = col("--accent2", "#e5573b"), gold = "#d9a441";
    const font = col("--font", "sans-serif");
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, width, height);
    const pp = previewProject(p, drag.current);
    const sel = new Set(drag.current?.kind === "move" ? drag.current.ids : selection);

    // Lanes
    pp.tracks.forEach((t, i) => {
      const y = trackTop(i, v);
      ctx.fillStyle = i % 2 ? "rgba(255,255,255,0.025)" : "rgba(0,0,0,0.10)";
      if (t.id === props.selTrack) ctx.fillStyle = "rgba(255,255,255,0.06)";
      ctx.fillRect(0, y, width, trackH);
      ctx.fillStyle = "rgba(255,255,255,0.07)";
      ctx.fillRect(0, y + trackH - 1, width, 1);
    });

    // Grid and ruler
    const step = tickStep(zoom.pxPerSec);
    const t0 = Math.floor(zoom.scroll / step) * step;
    ctx.fillStyle = "rgba(0,0,0,0.28)";
    ctx.fillRect(0, 0, width, RULER_H);
    ctx.font = "11px " + font;
    ctx.textBaseline = "middle";
    for (let t = t0; ; t += step) {
      const x = (t - zoom.scroll) * zoom.pxPerSec;
      if (x > width) break;
      const xs = Math.round(x) + 0.5;
      ctx.fillStyle = "rgba(255,255,255,0.06)";
      ctx.fillRect(xs, RULER_H, 1, height - RULER_H);
      ctx.fillStyle = muted;
      ctx.fillRect(xs, RULER_H - 8, 1, 8);
      const m = Math.floor(t / 60), s = t - m * 60;
      const label = step < 1 ? m + ":" + s.toFixed(step < 0.01 ? 3 : step < 0.1 ? 2 : 1).padStart(step < 0.01 ? 6 : step < 0.1 ? 5 : 4, "0") : m + ":" + String(Math.round(s)).padStart(2, "0");
      ctx.fillText(label, xs + 4, RULER_H / 2 - 2);
    }

    // Loop region
    const lp = drag.current?.kind === "ruler" && drag.current.moved ? { on: true, start: Math.min(drag.current.f0, drag.current.f1), end: Math.max(drag.current.f0, drag.current.f1) } : props.loop;
    if (lp.end > lp.start) {
      const a = frameToX(lp.start, v), b = frameToX(lp.end, v);
      ctx.fillStyle = lp.on ? "rgba(217,164,65,0.30)" : "rgba(217,164,65,0.10)";
      ctx.fillRect(a, 0, b - a, RULER_H);
      if (lp.on) { ctx.fillStyle = "rgba(217,164,65,0.06)"; ctx.fillRect(a, RULER_H, b - a, height - RULER_H); }
    }

    // Clips
    for (const c of pp.clips) {
      const ti = pp.tracks.findIndex((t) => t.id === c.track);
      if (ti < 0) continue;
      const tr = pp.tracks[ti];
      const x0 = frameToX(c.pos, v), x1 = frameToX(c.pos + c.len, v);
      if (x1 < 0 || x0 > width) continue;
      const y = trackTop(ti, v) + 3, h = trackH - 7;
      const on = sel.has(c.id);
      const muted_ = tr.mute || (pp.tracks.some((t) => t.solo) && !tr.solo);
      ctx.save();
      ctx.globalAlpha = muted_ ? 0.45 : 1;
      ctx.beginPath();
      ctx.roundRect(x0, y, Math.max(2, x1 - x0), h, 6);
      ctx.fillStyle = hexA(tr.color, on ? 0.34 : 0.22);
      ctx.fill();
      ctx.clip();
      const a = pp.assets[c.asset];
      const gain = Math.pow(10, c.gain_db / 20);
      const bodyTop = y + 16, bodyH = h - 18;
      if (a && loaded.has(c.asset)) {
        if (tr.view === "spectrogram") drawSpec(ctx, c, a.hash, bodyTop, bodyH, x0, x1);
        else drawWave(ctx, c, a.hash, Math.min(2, a.channels), bodyTop, bodyH, x0, x1, gain, tr.color);
      } else {
        ctx.fillStyle = muted; ctx.font = "11px " + font;
        ctx.fillText(a ? "audio missing" : "?", x0 + 6, y + h / 2);
      }
      // Fades: shaded triangles and the envelope line.
      const fi = fadeLen(pp, c.id, "in"), fo = fadeLen(pp, c.id, "out");
      ctx.fillStyle = "rgba(0,0,0,0.35)";
      if (fi > 0) { const xf = x0 + (fi / v.rate) * v.pxPerSec; ctx.beginPath(); ctx.moveTo(x0, y); ctx.lineTo(xf, y); ctx.lineTo(x0, y + h); ctx.fill(); }
      if (fo > 0) { const xf = x1 - (fo / v.rate) * v.pxPerSec; ctx.beginPath(); ctx.moveTo(x1, y); ctx.lineTo(xf, y); ctx.lineTo(x1, y + h); ctx.fill(); }
      ctx.restore();
      ctx.save();
      ctx.globalAlpha = muted_ ? 0.6 : 1;
      ctx.beginPath();
      ctx.roundRect(x0 + 0.5, y + 0.5, Math.max(2, x1 - x0) - 1, h - 1, 6);
      ctx.lineWidth = on ? 2 : 1;
      ctx.strokeStyle = on ? gold : hexA(tr.color, 0.8);
      ctx.stroke();
      // Title strip
      ctx.font = "600 11px " + font;
      ctx.fillStyle = text;
      const name = c.name + (c.gain_db !== 0 ? "  " + dbText(c.gain_db) : "");
      if (x1 - x0 > 30) ctx.fillText(name, Math.max(x0, 0) + 6, y + 9, Math.max(10, x1 - Math.max(x0, 0) - 12));
      // Fade handles
      if (x1 - x0 > FADE_HANDLE * 4) {
        const hx = [x0 + (fi / v.rate) * v.pxPerSec, x1 - (fo / v.rate) * v.pxPerSec];
        for (const hxx of hx) { ctx.fillStyle = on ? gold : "rgba(255,255,255,0.65)"; ctx.fillRect(hxx - 4, y + 1, 8, 6); }
      }
      ctx.restore();
    }

    // Markers
    ctx.font = "600 11px " + font;
    for (const m of pp.markers) {
      const x = Math.round(frameToX(m.pos, v)) + 0.5;
      if (x < -100 || x > width) continue;
      ctx.fillStyle = gold;
      ctx.beginPath(); ctx.moveTo(x, RULER_H); ctx.lineTo(x - 5, RULER_H - 8); ctx.lineTo(x + 5, RULER_H - 8); ctx.fill();
      ctx.fillRect(x, RULER_H, 1, height - RULER_H);
      if (m.text) { ctx.fillStyle = text; ctx.fillText(m.text, x + 7, RULER_H - 6); }
    }

    // Playhead
    const px = Math.round(frameToX(playhead, v)) + 0.5;
    if (px >= 0 && px <= width) {
      ctx.fillStyle = accent2;
      ctx.fillRect(px - 0.5, 0, 2, height);
      ctx.beginPath(); ctx.moveTo(px - 6, 0); ctx.lineTo(px + 7, 0); ctx.lineTo(px + 0.5, 9); ctx.fill();
    }

    function drawWave(ctx: CanvasRenderingContext2D, c: Clip, hash: string, chans: number, top: number, h: number, x0: number, x1: number, g: number, color: string) {
      const laneH = h / chans;
      const xa = Math.max(0, Math.floor(x0 * dpr)), xb = Math.min(W, Math.ceil(x1 * dpr));
      ctx.save();
      ctx.setTransform(1, 0, 0, 1, 0, 0);
      for (let ch = 0; ch < chans; ch++) {
        const mid = (top + laneH * ch + laneH / 2) * dpr;
        const amp = (laneH / 2 - 1) * dpr;
        ctx.fillStyle = hexA(color, 0.95);
        ctx.beginPath();
        let any = false;
        for (let X = xa; X < xb; X++) {
          const fa = (X / dpr / v.pxPerSec + v.scroll) * v.rate - c.pos + c.src_start;
          const fb = ((X + 1) / dpr / v.pxPerSec + v.scroll) * v.rate - c.pos + c.src_start;
          let ca = Math.floor(fa / spc), cb = Math.max(ca + 1, Math.floor(fb / spc));
          let mn = 1, mx = -1;
          for (let k = ca; k < cb; k++) {
            if (k < 0) continue;
            const t = Math.floor(k / TILE_COLS);
            const tile = peakCache.get(hash + "|" + ch + "|" + spc + "|" + t);
            if (!(tile instanceof Float32Array)) continue;
            const i = (k - t * TILE_COLS) * 3;
            if (i + 1 >= tile.length) continue;
            if (tile[i] < mn) mn = tile[i];
            if (tile[i + 1] > mx) mx = tile[i + 1];
          }
          if (mx < mn) continue;
          any = true;
          const yTop = mid - Math.min(1, mx * g) * amp, yBot = mid - Math.max(-1, mn * g) * amp;
          ctx.rect(X, yTop, 1, Math.max(1, yBot - yTop));
        }
        if (any) ctx.fill();
        ctx.fillStyle = "rgba(255,255,255,0.12)";
        ctx.fillRect(xa, Math.round(mid), xb - xa, 1);
      }
      ctx.restore();
    }

    function drawSpec(ctx: CanvasRenderingContext2D, c: Clip, hash: string, top: number, h: number, x0: number, x1: number) {
      const range = visibleSrc(c);
      if (!range) return;
      ctx.imageSmoothingEnabled = true;
      for (const t of tilesFor(range[0], range[1], specSpc, SPEC_COLS)) {
        const tile = specCache.get(hash + "|" + specSpc + "|" + t);
        if (!(tile instanceof HTMLCanvasElement)) continue;
        const fStart = t * specSpc * SPEC_COLS;
        const fEnd = fStart + tile.width * specSpc;
        const xs = frameToX(c.pos + (fStart - c.src_start), v), xe = frameToX(c.pos + (fEnd - c.src_start), v);
        ctx.drawImage(tile, xs, top, xe - xs, h);
      }
      void x0; void x1;
    }
  });

  // ---- Pointer interaction ----
  const pos = (e: React.PointerEvent) => { const r = canvasRef.current!.getBoundingClientRect(); return { x: e.clientX - r.left, y: e.clientY - r.top }; };

  function onDown(e: React.PointerEvent<HTMLCanvasElement>) {
    if (e.button !== 0) return;
    const { x, y } = pos(e);
    (e.target as HTMLElement).setPointerCapture(e.pointerId);
    if (y < RULER_H) {
      const f = xToFrame(x, v);
      drag.current = { kind: "ruler", x0: x, f0: f, f1: f, moved: false };
      return;
    }
    const hit = hitTest(p, x, y, v);
    if (!hit) { drag.current = { kind: "lane", x0: x, moved: false }; const ti = trackAt(y, v, p.tracks.length); if (ti >= 0) props.onSelectTrack(p.tracks[ti].id); return; }
    props.onSelectTrack(p.tracks[hit.track].id);
    if (hit.zone === "in" || hit.zone === "out") drag.current = { kind: "trim", hit, x0: x, to: hit.zone === "in" ? hit.clip.pos : hit.clip.pos + hit.clip.len, moved: false };
    else if (hit.zone === "fade_in" || hit.zone === "fade_out") drag.current = { kind: "fade", hit, x0: x, len: fadeLen(p, hit.clip.id, hit.zone === "fade_in" ? "in" : "out"), moved: false };
    else {
      let ids = selection.includes(hit.clip.id) ? selection : [hit.clip.id];
      if (e.shiftKey) ids = selection.includes(hit.clip.id) ? selection : [...selection, hit.clip.id];
      drag.current = { kind: "move", hit, x0: x, y0: y, ids, delta: 0, trackOffset: 0, moved: false, shift: e.shiftKey };
    }
  }

  function onMove(e: React.PointerEvent<HTMLCanvasElement>) {
    const { x, y } = pos(e);
    const d = drag.current;
    const cv = canvasRef.current!;
    if (!d) {
      const hit = y < RULER_H ? null : hitTest(p, x, y, v);
      cv.style.cursor = y < RULER_H ? "text" : !hit ? "default" : hit.zone === "in" || hit.zone === "out" ? "ew-resize" : hit.zone.startsWith("fade") ? "pointer" : "grab";
      return;
    }
    if (!d.moved && Math.abs(x - d.x0) < 3 && (d.kind !== "move" || Math.abs(y - d.y0) < 3)) return;
    d.moved = true;
    const exclude = new Set(d.kind === "move" ? d.ids : d.kind === "trim" || d.kind === "fade" ? [d.hit.clip.id] : []);
    const targets = snapOn ? snapTargets(p, playhead, exclude) : [];
    const sn = (f: number) => (snapOn ? snap(f, targets, v) : f);
    if (d.kind === "ruler") d.f1 = sn(xToFrame(x, v));
    else if (d.kind === "move") {
      const c = d.hit.clip;
      const raw = Math.round(((x - d.x0) / v.pxPerSec) * v.rate);
      let np = Math.max(0, c.pos + raw);
      const s1 = sn(np), s2 = sn(np + c.len) - c.len;
      np = s1 !== np ? s1 : s2 !== np ? s2 : np;
      const minPos = Math.min(...p.clips.filter((k) => d.ids.includes(k.id)).map((k) => k.pos));
      d.delta = Math.max(-minPos, np - c.pos);
      const idx = d.ids.map((id) => p.tracks.findIndex((t) => t.id === p.clips.find((k) => k.id === id)?.track));
      const ti = trackAt(Math.max(RULER_H + 1, y), v, p.tracks.length);
      let off = ti < 0 ? (y < RULER_H ? -d.hit.track : p.tracks.length - 1 - d.hit.track) : ti - d.hit.track;
      off = Math.max(-Math.min(...idx), Math.min(p.tracks.length - 1 - Math.max(...idx), off));
      d.trackOffset = off;
      cv.style.cursor = "grabbing";
    } else if (d.kind === "trim") {
      const c = d.hit.clip;
      const f = sn(xToFrame(x, v));
      if (d.hit.zone === "in") d.to = Math.max(Math.max(0, c.pos - c.src_start), Math.min(c.pos + c.len - 1, f));
      else d.to = Math.max(c.pos + 1, Math.min(c.pos + (assetFramesAt(p, c.asset) - c.src_start), f));
    } else if (d.kind === "fade") {
      const c = d.hit.clip;
      const f = sn(xToFrame(x, v));
      d.len = Math.max(0, Math.min(c.len, d.hit.zone === "fade_in" ? f - c.pos : c.pos + c.len - f));
    }
    setDragGen((g) => g + 1);
  }

  async function onUp(e: React.PointerEvent<HTMLCanvasElement>) {
    const d = drag.current;
    drag.current = null;
    if (!d) return;
    const { x } = pos(e);
    try {
      if (d.kind === "ruler") {
        if (d.moved && Math.abs(d.f1 - d.f0) > 0) props.onLoop(Math.min(d.f0, d.f1), Math.max(d.f0, d.f1));
        else props.onSeek(snapOn ? snap(d.f0, snapTargets(p, playhead, new Set()), v) : d.f0);
      } else if (d.kind === "lane") {
        if (!d.moved) { props.onSelect([]); props.onSeek(xToFrame(x, v)); }
      } else if (d.kind === "move") {
        if (!d.moved) {
          const id = d.hit.clip.id;
          if (d.shift) props.onSelect(selection.includes(id) ? selection.filter((s) => s !== id) : [...selection, id]);
          else props.onSelect([id]);
          props.onSeek(xToFrame(x, v));
        } else {
          props.onSelect(d.ids);
          if (d.delta !== 0 || d.trackOffset !== 0) await props.onEdit({ op: "move_clips", clips: d.ids, delta: d.delta, track_offset: d.trackOffset });
        }
      } else if (d.kind === "trim" && d.moved) {
        await props.onEdit({ op: "trim_clip", clip: d.hit.clip.id, edge: d.hit.zone === "in" ? "in" : "out", to: d.to });
      } else if (d.kind === "fade" && d.moved) {
        await props.onEdit({ op: "set_fade", clip: d.hit.clip.id, edge: d.hit.zone === "fade_in" ? "in" : "out", len: d.len, curve: "equal_power" });
      }
    } catch (err) {
      props.onError(errText(err));
    }
    setDragGen((g) => g + 1);
  }

  function onDouble(e: React.MouseEvent<HTMLCanvasElement>) {
    const r = canvasRef.current!.getBoundingClientRect();
    const x = e.clientX - r.left, y = e.clientY - r.top;
    if (y >= RULER_H) return;
    const m = p.markers.find((mk) => Math.abs(frameToX(mk.pos, v) - x) <= 6);
    if (m) void props.onEdit({ op: "remove_marker", marker: m.id }).catch((er) => props.onError(errText(er)));
  }

  void dragGen;
  const lengthSecs = Math.max(view.length / p.sample_rate, playhead / p.sample_rate) + 10;
  const visibleSecs = width / zoom.pxPerSec;
  const maxScroll = Math.max(0, lengthSecs - visibleSecs);

  return (
    <div className="timeline glass">
      <div className="tl-scroll">
        <div className="tl-inner" style={{ height }}>
          <div className="tl-heads">
            <div className="tl-head-top" style={{ height: RULER_H }}>
              <button className="btn ghost small" title="Add a track" onClick={() => void props.onEdit({ op: "add_track" }).catch((er) => props.onError(errText(er)))}><Plus className="icon" />Track</button>
              <span className="muted small">{p.tracks.length} tracks</span>
            </div>
            {p.tracks.map((t) => <TrackHeader key={t.id} t={t} h={trackH} on={t.id === props.selTrack} onSelect={() => props.onSelectTrack(t.id)} onEdit={props.onEdit} onError={props.onError} canRemove={p.tracks.length > 1} />)}
          </div>
          <div className="tl-canvas-wrap" ref={wrapRef}>
            <canvas ref={canvasRef} style={{ width, height, display: "block", touchAction: "none" }} aria-label="Timeline: click to place the playhead, drag clips to move them, drag clip edges to trim, drag the small top handles to fade, drag the ruler to set a loop"
              onPointerDown={onDown} onPointerMove={onMove} onPointerUp={(e) => void onUp(e)} onPointerCancel={() => { drag.current = null; setDragGen((g) => g + 1); }} onDoubleClick={onDouble} />
          </div>
        </div>
      </div>
      <div className="tl-hscroll">
        <input type="range" min={0} max={maxScroll} step={0.01} value={Math.min(zoom.scroll, maxScroll)} aria-label="Scroll the timeline" onChange={(e) => props.onZoom({ ...zoom, scroll: Number(e.target.value) })} />
      </div>
    </div>
  );
}

function hexA(hex: string, a: number): string {
  const h = /^#[0-9a-f]{6}$/i.test(hex) ? hex : "#e5573b";
  return "rgba(" + parseInt(h.slice(1, 3), 16) + "," + parseInt(h.slice(3, 5), 16) + "," + parseInt(h.slice(5, 7), 16) + "," + a + ")";
}

function TrackHeader({ t, h, on, onSelect, onEdit, onError, canRemove }: { t: Track; h: number; on: boolean; onSelect(): void; onEdit(e: Edit): Promise<unknown>; onError(m: string): void; canRemove: boolean }) {
  const [name, setName] = useState(t.name);
  useEffect(() => setName(t.name), [t.name]);
  const set = (patch: Omit<Extract<Edit, { op: "set_track" }>, "op" | "track">) => void onEdit({ op: "set_track", track: t.id, ...patch }).catch((e) => onError(errText(e)));
  return (
    <div className={"track-head" + (on ? " on" : "")} style={{ height: h, borderLeftColor: t.color }} onMouseDown={onSelect}>
      <div className="th-row">
        <input className="th-name" value={name} aria-label="Track name" onChange={(e) => setName(e.target.value)}
          onBlur={() => { const n = name.trim(); if (n && n !== t.name) set({ name: n }); else setName(t.name); }}
          onKeyDown={(e) => { e.stopPropagation(); if (e.key === "Enter") (e.target as HTMLInputElement).blur(); }} />
        <button className="icon-btn tiny ghost" title="Remove this track" aria-label="Remove track" disabled={!canRemove} onClick={() => void onEdit({ op: "remove_track", track: t.id }).catch((e) => onError(errText(e)))}><Trash2 className="icon" /></button>
      </div>
      <div className="th-row th-btns">
        <button className={"tbtn arm" + (t.arm ? " on" : "")} title="Arm for recording (R records)" aria-pressed={t.arm} onClick={() => set({ arm: !t.arm })}><Mic className="icon" /></button>
        <button className={"tbtn mute" + (t.mute ? " on" : "")} title="Mute" aria-pressed={t.mute} onClick={() => set({ mute: !t.mute })}>M</button>
        <button className={"tbtn solo" + (t.solo ? " on" : "")} title="Solo" aria-pressed={t.solo} onClick={() => set({ solo: !t.solo })}>S</button>
        <span className="th-fill" />
        <div className="seg mini" role="group" aria-label="Track view">
          <button className={t.view === "wave" ? "on" : ""} title="Waveform" aria-pressed={t.view === "wave"} onClick={() => set({ view: "wave" })}><AudioWaveform className="icon" /></button>
          <button className={t.view === "spectrogram" ? "on" : ""} title="Spectrogram" aria-pressed={t.view === "spectrogram"} onClick={() => set({ view: "spectrogram" })}><BarChart3 className="icon" /></button>
        </div>
      </div>
      <CommitSlider label="Vol" min={-60} max={12} step={0.5} value={t.gain_db} format={(x) => dbText(x)} resetTo={0} onCommit={(x) => set({ gain_db: x })} />
      <CommitSlider label="Pan" min={-1} max={1} step={0.05} value={t.pan} format={(x) => (Math.abs(x) < 0.025 ? "C" : (x < 0 ? "L" : "R") + Math.round(Math.abs(x) * 100))} resetTo={0} onCommit={(x) => set({ pan: x })} />
    </div>
  );
}
