import { describe, expect, it } from "vitest";
import libRs from "../../src-tauri/src/lib.rs?raw";
import { COMMANDS, VERSION } from "./api";
import pkg from "../../package.json";
import tauriConf from "../../src-tauri/tauri.conf.json";
import cargoToml from "../../Cargo.toml?raw";
import changelog from "../../CHANGELOG.md?raw";
import { dbText, fileName, grFill, grText, liveLufsText, meterFill, timecode, toDb } from "./format";
import { SHORTCUTS, shortcutFor } from "./shortcuts";
import { DEFAULT_SETTINGS, THEMES, normalizeSettings, resolveTheme, themeKey } from "./theme";
import { RULER_H, fitZoom, frameToX, hitTest, samplesPerColumn, snap, tilesFor, xToFrame, zoomAround, type View } from "./timeline";
import type { Project } from "./types";
import { DITHERS, LOUDNESS_TARGETS, targetFor, usesDither } from "./exportPresets";
import presetsRs from "../../crates/tekwave-cli/src/render.rs?raw";

function hasWorkspaceVersion(toml: string, version: string): boolean {
  return new RegExp("\\[workspace\\.package\\]\\r?\\nversion = \"" + version.replace(/\./g, "\\.") + "\"").test(toml);
}

const v: View = { pxPerSec: 100, scroll: 0, rate: 48000, trackH: 100 };

function project(): Project {
  return {
    format: "tekwave-project", version: 1, name: "t", sample_rate: 48000,
    assets: { a1: { file: "audio/a.wav", hash: "h", rate: 48000, channels: 2, frames: 480000, origin: { kind: "import", name: "a.wav" } } },
    tracks: [{ id: "t1", name: "One", gain_db: 0, pan: 0, mute: false, solo: false, arm: false, color: "#E5573B", view: "wave", inserts: [] }, { id: "t2", name: "Two", gain_db: 0, pan: 0, mute: false, solo: false, arm: false, color: "#D9A441", view: "wave", inserts: [] }],
    clips: [{ id: "c1", track: "t1", asset: "a1", pos: 48000, src_start: 0, len: 96000, gain_db: 0, name: "c1" }],
    fades: [], markers: [{ id: "m1", pos: 240000, text: "x" }], master: { gain_db: 0, inserts: [] }, next_id: 5,
  };
}

describe("window and Rust stay in step", () => {
  it("every command the window calls is registered in lib.rs", () => {
    const handler = libRs.slice(libRs.indexOf("generate_handler!["));
    for (const c of COMMANDS) expect(handler, c).toMatch(new RegExp("\\b" + c + "\\b"));
    for (const c of COMMANDS) expect(libRs, c).toContain("fn " + c + "(");
  });
});

describe("format", () => {
  it("timecode is MM:SS.mmm", () => {
    expect(timecode(0, 48000)).toBe("00:00.000");
    expect(timecode(48000 * 61.5, 48000)).toBe("01:01.500");
    expect(timecode(44100 * 3600, 44100)).toBe("60:00.000");
    expect(timecode(-5, 48000)).toBe("00:00.000");
  });
  it("levels", () => {
    expect(toDb(1)).toBeCloseTo(0);
    expect(toDb(0)).toBe(-90);
    expect(meterFill(1)).toBe(1);
    expect(meterFill(0)).toBe(0);
    expect(dbText(3)).toBe("+3.0 dB");
    expect(dbText(-200)).toBe("-inf dB");
    expect(fileName("C:\\Music\\Show.tekwave")).toBe("Show.tekwave");
  });
});

describe("themes", () => {
  it("Ember is the default and is named simply Ember", () => {
    expect(DEFAULT_SETTINGS.theme).toBe("ember");
    expect(THEMES.ember.label).toBe("Ember");
    expect(themeKey("TekTribe Ember")).toBe("ember");
    expect(DEFAULT_SETTINGS.updateCheck).toBe(false);
  });
  it("Jungle uses the agreed colours", () => {
    const j = resolveTheme({ ...DEFAULT_SETTINGS, theme: "jungle" });
    expect(j.text).toBe("#ffffff");
    expect(j.accent).toBe("#005500");
    expect(j.bg3).toBe("#00aa00");
    expect(j.button).toBe("#00ff7f");
  });
  it("custom colours apply only to the custom theme and are cleaned", () => {
    const s = normalizeSettings({ theme: "custom", custom: { text: "#ABCDEF", accent: "nope", background: null, button: null }, fontSize: 99 });
    expect(s.custom.text).toBe("#abcdef");
    expect(s.custom.accent).toBeNull();
    expect(s.fontSize).toBe(24);
    expect(resolveTheme(s).text).toBe("#abcdef");
    expect(resolveTheme({ ...s, theme: "ember" }).text).toBe(THEMES.ember.vars.text);
  });
});

describe("timeline geometry", () => {
  it("frames and pixels round-trip", () => {
    expect(frameToX(48000, v)).toBe(100);
    expect(xToFrame(100, v)).toBe(48000);
    expect(xToFrame(-50, v)).toBe(0);
  });
  it("hit testing finds edges, body and fade handles", () => {
    const p = project();
    const y = RULER_H + 50;
    expect(hitTest(p, 101, y, v)?.zone).toBe("in");
    expect(hitTest(p, 299, y, v)?.zone).toBe("out");
    expect(hitTest(p, 200, y, v)?.zone).toBe("body");
    expect(hitTest(p, 100, RULER_H + 5, v)?.zone).toBe("fade_in");
    expect(hitTest(p, 50, y, v)).toBeNull();
    expect(hitTest(p, 200, RULER_H + 150, v)).toBeNull();
  });
  it("snaps within 8 px only", () => {
    expect(snap(48000 + 2000, [48000], v)).toBe(48000);
    expect(snap(48000 + 6000, [48000], v)).toBe(54000);
  });
  it("tiles and zoom", () => {
    expect(samplesPerColumn(0.3)).toBe(1);
    expect(samplesPerColumn(300)).toBe(256);
    expect(tilesFor(0, 1024 * 256 * 2 + 1, 256)).toEqual([0, 1, 2]);
    const z = zoomAround(v, 2, 200);
    expect(z.pxPerSec).toBe(200);
    expect(z.scroll).toBeCloseTo(1);
    expect(fitZoom(48000 * 100, 48000, 1050).pxPerSec).toBeCloseTo(10);
  });
});

describe("shortcuts", () => {
  const k = (key: string, mods: Partial<{ ctrlKey: boolean; shiftKey: boolean }> = {}) => shortcutFor({ key, ctrlKey: false, metaKey: false, shiftKey: false, altKey: false, ...mods });
  it("map the documented keys", () => {
    expect(k(" ")).toBe("play");
    expect(k("R")).toBe("record");
    expect(k("s")).toBe("split");
    expect(k("Delete")).toBe("delete");
    expect(k("Delete", { shiftKey: true })).toBe("rippleDelete");
    expect(k("d", { ctrlKey: true })).toBe("duplicate");
    expect(k("z", { ctrlKey: true })).toBe("undo");
    expect(k("y", { ctrlKey: true })).toBe("redo");
    expect(k("+")).toBe("zoomIn");
    expect(k("-")).toBe("zoomOut");
    expect(new Set(SHORTCUTS.map((s) => s.action)).size).toBe(SHORTCUTS.length);
  });
});

describe("export presets", () => {
  it("every Rust preset's level matches a loudness target in the window", () => {
    const opt = String.raw`(None|Some\((-?[\d.]+)\))`;
    const re = new RegExp(String.raw`ExportPreset \{ id: "(\w+)".*?lufs: ${opt}, peak_db: ${opt}, rms_db: ${opt}, ceiling_db: ${opt}, dither: Dither::(\w+)`, "g");
    const found = [...presetsRs.matchAll(re)];
    expect(found.length).toBe(7);
    const n = (s: string | undefined) => (s !== undefined ? Number(s) : null);
    for (const m of found) {
      expect(targetFor({ lufs: n(m[3]), peakDb: n(m[5]), rmsDb: n(m[7]), ceilingDb: n(m[9]) }), m[1]).not.toBeNull();
      expect(DITHERS.map((d) => d.id)).toContain(m[10].toLowerCase());
    }
  });
  it("matches targets and knows which formats dither", () => {
    expect(targetFor({ lufs: -16, peakDb: null })).toBe("-16");
    expect(targetFor({ lufs: null, peakDb: -1 })).toBe("peak");
    expect(targetFor({ rmsDb: -20, ceilingDb: -3 })).toBe("rms-20");
    expect(targetFor({ lufs: -9, peakDb: null })).toBeNull();
    expect(LOUDNESS_TARGETS[0].id).toBe("none");
    expect(usesDither("wav16") && usesDither("flac24")).toBe(true);
    expect(usesDither("wav32f") || usesDither("mp3")).toBe(false);
  });
});

describe("live loudness readout", () => {
  it("shows dashes until a reading exists", () => {
    expect(liveLufsText(null, null)).toBe("M --  S -- LUFS");
    expect(liveLufsText(-18.24, null)).toBe("M -18.2  S -- LUFS");
    expect(liveLufsText(-18.24, -19.96)).toBe("M -18.2  S -20.0 LUFS");
    expect(liveLufsText(Number.NaN, undefined)).toBe("M --  S -- LUFS");
  });
});

describe("gain-reduction meter and close-the-gap setting", () => {
  it("fills 0..24 dB and reads as a cut", () => {
    expect(grFill(0)).toBe(0);
    expect(grFill(6)).toBe(0.25);
    expect(grFill(48)).toBe(1);
    expect(grFill(Number.NaN)).toBe(0);
    expect(grText(0.01)).toBe("0 dB");
    expect(grText(3.24)).toBe("-3.2 dB");
  });
  it("close the gap is on by default and a saved off stays off", () => {
    expect(DEFAULT_SETTINGS.closeGaps).toBe(true);
    expect(normalizeSettings({}).closeGaps).toBe(true);
    expect(normalizeSettings({ closeGaps: false }).closeGaps).toBe(false);
  });
});

describe("version", () => {
  it("is the same everywhere the repo keeps it, and the changelog leads with it", () => {
    expect(pkg.version).toBe(VERSION);
    expect(tauriConf.version).toBe(VERSION);
    expect(hasWorkspaceVersion(cargoToml, VERSION)).toBe(true);
    expect(changelog.match(/^## (\S+)/m)?.[1]).toBe(VERSION);
  });

  it("is found in Cargo.toml whichever line endings the checkout uses (Windows CI checks out CRLF)", () => {
    expect(hasWorkspaceVersion(cargoToml.replace(/\r?\n/g, "\n"), VERSION)).toBe(true);
    expect(hasWorkspaceVersion(cargoToml.replace(/\r?\n/g, "\r\n"), VERSION)).toBe(true);
    expect(hasWorkspaceVersion(cargoToml.replace(/\r?\n/g, "\r\n"), "9.9.9")).toBe(false);
  });
});
