import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AudioLines, Sparkles, FileAudio, FolderOpen } from "lucide-react";
import { TitleBar } from "./components/TitleBar";
import { Transport } from "./components/Transport";
import { Timeline, type Zoom } from "./components/Timeline";
import { EffectsPanel } from "./components/EffectsPanel";
import type { EqPreset } from "./components/InsertChain";
import { AboutModal, ExportModal, SettingsModal, exportSummary } from "./components/Dialogs";
import { Toasts, type Toast } from "./components/Toasts";
import { api, confirmDiscard, isDesktop, onDropFiles, pickAudioFiles, pickProject, pickSaveProject } from "./lib/api";
import { errText, fileName } from "./lib/format";
import { DEFAULT_SETTINGS, applyTheme, normalizeSettings } from "./lib/theme";
import { fitZoom, zoomAround } from "./lib/timeline";
import { shortcutFor } from "./lib/shortcuts";
import { settingsDialog } from "./lib/settingsDialog";
import type { ClipFx, DeviceList, Edit, FfmpegStatus, ProjectView, Settings, TransportState } from "./lib/types";

const IDLE: TransportState = {
  position: 0, rate: 48000, length: 0, playing: false, recording: false, recordedFrames: 0, loopOn: false, loopStart: 0, loopEnd: 0,
  master: { peak: [0, 0], rms: [0, 0], clipped: false, lufsMomentary: null, lufsShort: null }, input: { peak: [0, 0], rms: [0, 0], clipped: false, lufsMomentary: null, lufsShort: null }, output: null, gainReduction: [],
};

export default function App() {
  const [settings, setSettings] = useState<Settings>(DEFAULT_SETTINGS);
  const [view, setView] = useState<ProjectView | null>(null);
  const [selection, setSelection] = useState<string[]>([]);
  const [selTrack, setSelTrack] = useState<string | null>(null);
  const [tp, setTp] = useState<TransportState>(IDLE);
  const [zoom, setZoom] = useState<Zoom>({ pxPerSec: 60, scroll: 0 });
  const [devices, setDevices] = useState<DeviceList | null>(null);
  const [ffmpeg, setFfmpeg] = useState<FfmpegStatus | null>(null);
  const [lufs, setLufs] = useState<number | null>(null);
  const [presets, setPresets] = useState<EqPreset[]>([]);
  const [modal, setModal] = useState<"settings" | "about" | "export" | null>(null);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const toastId = useRef(1);
  const timelineW = useRef(1200);

  const toast = useCallback((text: string, tone: Toast["tone"] = "info") => {
    const id = toastId.current++;
    setToasts((t) => [...t.slice(-3), { id, text, tone }]);
    window.setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), tone === "error" ? 8000 : 4000);
  }, []);
  const fail = useCallback((e: unknown) => toast(errText(e), "error"), [toast]);

  // Startup: settings, the open project, devices, FFmpeg.
  useEffect(() => {
    applyTheme(DEFAULT_SETTINGS);
    if (!isDesktop) return;
    void (async () => {
      try {
        const s = normalizeSettings(await api.getSettings());
        setSettings(s); applyTheme(s);
        setView(await api.projectState());
        setDevices(await api.devices());
        setFfmpeg(await api.ffmpeg());
        setPresets(await api.eqPresets().catch(() => []));
      } catch (e) { fail(e); }
    })();
  }, [fail]);

  const adopt = useCallback((v: ProjectView, fit = false) => {
    setView(v);
    const ids = new Set(v.project.clips.map((c) => c.id));
    setSelection((s) => s.filter((id) => ids.has(id)));
    setSelTrack((t) => (t && v.project.tracks.some((x) => x.id === t) ? t : v.project.tracks[0]?.id ?? null));
    if (fit) setZoom(fitZoom(v.length, v.project.sample_rate, timelineW.current));
    if (v.problems.length) toast(v.problems.length + " audio file(s) could not be loaded: " + v.problems[0], "warn");
  }, [toast]);

  // Transport polling: fast while playing or recording, slow otherwise.
  const live = tp.playing || tp.recording;
  useEffect(() => {
    if (!isDesktop) return;
    let alive = true;
    const tick = async () => {
      try { const t = await api.transport(); if (alive) setTp(t); } catch { /* window closing */ }
    };
    const id = window.setInterval(() => void tick(), live ? 33 : 250);
    void tick();
    return () => { alive = false; window.clearInterval(id); };
  }, [live]);

  // Keep the playhead on screen while playing.
  useEffect(() => {
    if (!tp.playing || !view) return;
    const secs = tp.position / view.project.sample_rate;
    const visible = timelineW.current / zoom.pxPerSec;
    if (secs > zoom.scroll + visible * 0.95 || secs < zoom.scroll) setZoom((z) => ({ ...z, scroll: Math.max(0, secs - visible * 0.05) }));
  }, [tp.position, tp.playing, view, zoom.pxPerSec, zoom.scroll]);

  // ---- Actions ----
  const dirty = view?.history.dirty ?? false;
  const guard = async () => !dirty || (await confirmDiscard());
  const run = async (f: () => Promise<void>) => { try { await f(); } catch (e) { fail(e); } };

  const onEdit = useCallback(async (e: Edit) => {
    const r = await api.edit(e);
    adopt(r.view);
    if (r.outcome.select.length) setSelection(r.outcome.select);
    return r;
  }, [adopt]);
  const editSafe = (e: Edit) => void onEdit(e).catch(fail);
  const onFx = (fx: ClipFx, label: string) => void run(async () => {
    const r = await api.clipFx(selection, fx);
    adopt(r.view);
    toast(r.note ? label + " (" + r.note + ")" : label, r.note ? "warn" : "info");
  });

  const a = {
    newProject: () => run(async () => { if (await guard()) { adopt(await api.newProject(undefined, settings.defaultSampleRate), true); setLufs(null); } }),
    open: () => run(async () => {
      if (!(await guard())) return;
      const p = await pickProject();
      if (p) { adopt(await api.openProject(p), true); setLufs(null); toast("Opened " + fileName(p)); }
    }),
    saveAs: () => run(async () => {
      const p = await pickSaveProject(view?.project.name ?? "Untitled");
      if (p) { const out = await api.saveProjectAs(p); adopt(await api.projectState()); toast("Saved " + fileName(out)); }
    }),
    save: () => run(async () => {
      if (!view?.path) return a.saveAs();
      const out = await api.saveProject();
      adopt(await api.projectState());
      toast("Saved " + fileName(out));
    }),
    demo: () => run(async () => { if (await guard()) { adopt(await api.createDemo(), true); toast("Demo project loaded: three tracks with EQ, fades and markers."); } }),
    importFiles: (paths: string[]) => run(async () => {
      if (!paths.length) return;
      const r = await api.importAudio(paths, null, tp.position);
      adopt(r.view);
      setSelection(r.clips);
      if (r.clips.length) toast("Imported " + r.clips.length + " file(s)");
      for (const e of r.errors) toast(e, "error");
    }),
    import: () => run(async () => a.importFiles(await pickAudioFiles())),
    close: () => run(async () => {
      if (!(await guard())) return;
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      await getCurrentWindow().destroy();
    }),
    play: () => run(async () => setTp(tp.playing ? await api.pause() : await api.play())),
    stop: () => run(async () => {
      if (tp.recording) await a.recordStop();
      setTp(await api.stop());
    }),
    recordStop: async () => {
      const r = await api.recordStop();
      adopt(r.view);
      setSelection(r.outcome.select);
      toast("Recording added");
    },
    record: () => run(async () => {
      if (tp.recording) { await a.recordStop(); setTp(await api.transport()); return; }
      if (!view?.project.tracks.some((t) => t.arm)) toast("No track is armed, so the take goes on a new track.", "warn");
      setTp(await api.recordStart());
    }),
    loop: () => run(async () => {
      const has = tp.loopEnd > tp.loopStart;
      if (has) setTp(await api.setLoop(!tp.loopOn, tp.loopStart, tp.loopEnd));
      else if (view) { const len = view.length || view.project.sample_rate * 10; setTp(await api.setLoop(true, 0, len)); toast("Looping the whole project. Drag across the ruler to loop a part."); }
    }),
    seek: (f: number) => void run(async () => setTp(await api.seek(f))),
    setLoopRange: (s: number, e: number) => void run(async () => setTp(await api.setLoop(true, s, e))),
    split: () => editSafe({ op: "split", clips: selection, at: tp.position }),
    del: (ripple: boolean) => { if (selection.length) editSafe({ op: "delete_clips", clips: selection, ripple }); },
    dup: () => { if (selection.length) editSafe({ op: "duplicate_clips", clips: selection }); },
    marker: () => editSafe({ op: "add_marker", pos: tp.position, text: "Marker " + ((view?.project.markers.length ?? 0) + 1) }),
    undo: () => run(async () => adopt(await api.undo())),
    redo: () => run(async () => adopt(await api.redo())),
    zoomBy: (f: number) => setZoom((z) => zoomAround({ ...z, rate: 48000, trackH: 0 }, f, timelineW.current / 2)),
    fit: () => { if (view) setZoom(fitZoom(view.length, view.project.sample_rate, timelineW.current)); },
    measure: () => run(async () => { const m = await api.loudness(null); setLufs(m.integratedLufs); }),
    saveSettings: async (s: Settings): Promise<Settings | null> => { try { const saved = await api.saveSettings(s); settingsRef.current = saved; setSettings(saved); applyTheme(saved); setFfmpeg(await api.ffmpeg()); return saved; } catch (e) { fail(e); return null; } },
    device: (k: "inputDevice" | "outputDevice", name: string) => void a.saveSettings({ ...settings, [k]: name }),
  };
  const aRef = useRef(a);
  aRef.current = a;
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  const dialog = useMemo(() => settingsDialog({ apply: applyTheme, save: (s) => aRef.current.saveSettings(s), saved: () => settingsRef.current, close: () => setModal(null) }), []);

  // Files dropped on the window are imported at the playhead.
  useEffect(() => {
    let off: (() => void) | undefined;
    void onDropFiles((paths) => aRef.current.importFiles(paths)).then((f) => { off = f; });
    return () => off?.();
  }, []);

  // Keyboard shortcuts (ignored while typing in a field or with a dialog open).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const el = e.target as HTMLElement | null;
      if (modal || (el && (el.tagName === "INPUT" && (el as HTMLInputElement).type !== "range" && (el as HTMLInputElement).type !== "checkbox" || el.tagName === "TEXTAREA" || el.tagName === "SELECT"))) return;
      const act = shortcutFor(e);
      if (!act) return;
      e.preventDefault();
      const x = aRef.current;
      switch (act) {
        case "play": void x.play(); break;
        case "record": void x.record(); break;
        case "loop": void x.loop(); break;
        case "split": x.split(); break;
        case "delete": x.del(settings.rippleDefault); break;
        case "rippleDelete": x.del(true); break;
        case "duplicate": x.dup(); break;
        case "zoomIn": x.zoomBy(1.5); break;
        case "zoomOut": x.zoomBy(1 / 1.5); break;
        case "fit": x.fit(); break;
        case "marker": x.marker(); break;
        case "undo": void x.undo(); break;
        case "redo": void x.redo(); break;
        case "save": void x.save(); break;
        case "saveAs": void x.saveAs(); break;
        case "open": void x.open(); break;
        case "new": void x.newProject(); break;
        case "import": void x.import(); break;
        case "export": setModal("export"); break;
        case "home": x.seek(0); break;
        case "selectAll": if (view) setSelection(view.project.clips.map((c) => c.id)); break;
        case "deselect": setSelection([]); break;
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [modal, settings.rippleDefault, view]);

  const trackH = Math.round(settings.fontSize * 7.4);
  const label = view ? (view.path ? fileName(view.path) : view.project.name) : "";
  const loop = { on: tp.loopOn, start: tp.loopStart, end: tp.loopEnd };

  return (
    <div className="app">
      <TitleBar label={label} dirty={dirty} a={{ onNew: a.newProject, onOpen: a.open, onSave: a.save, onDemo: a.demo, onImport: a.import, onExport: () => setModal("export"), onSettings: () => setModal("settings"), onAbout: () => setModal("about"), onClose: a.close }} />
      {view ? (
        <div className="shell">
          <Transport t={tp} rate={view.project.sample_rate} devices={devices} inputDevice={settings.inputDevice} outputDevice={settings.outputDevice} snap={settings.snap} lufs={lufs}
            canUndo={view.history.canUndo} canRedo={view.history.canRedo} undoLabel={view.history.undoLabel} redoLabel={view.history.redoLabel}
            on={{ play: a.play, stop: a.stop, record: a.record, loop: a.loop, snap: () => void a.saveSettings({ ...settings, snap: !settings.snap }), zoomIn: () => a.zoomBy(1.5), zoomOut: () => a.zoomBy(1 / 1.5), fit: a.fit, marker: a.marker, split: a.split, undo: a.undo, redo: a.redo, measure: a.measure, input: (n) => a.device("inputDevice", n), output: (n) => a.device("outputDevice", n) }} />
          <div className="workspace">
            <div className="tl-host" ref={(el) => { if (el) timelineW.current = Math.max(300, el.clientWidth - settings.fontSize * 15); }}>
              {view.project.clips.length === 0 ? (
                <div className="empty-hint glass">
                  <AudioLines className="icon big" />
                  <p><strong>Drop audio files here</strong>, or:</p>
                  <div className="row-btns center">
                    <button className="btn" onClick={() => void a.import()}><FileAudio className="icon" />Import audio</button>
                    <button className="btn ghost" onClick={() => void a.open()}><FolderOpen className="icon" />Open project</button>
                    <button className="btn ghost" onClick={() => void a.demo()}><Sparkles className="icon" />Try the demo</button>
                  </div>
                  <p className="hint">Arm a track (microphone button) and press R to record.</p>
                </div>
              ) : null}
              <Timeline view={view} selection={selection} onSelect={setSelection} selTrack={selTrack} onSelectTrack={setSelTrack} playhead={tp.position} loop={loop}
                zoom={zoom} onZoom={setZoom} snapOn={settings.snap} trackH={trackH} onEdit={onEdit} onSeek={a.seek} onLoop={a.setLoopRange} onError={(m) => toast(m, "error")} />
            </div>
            <EffectsPanel p={view.project} selection={selection} selTrack={selTrack} ripple={settings.rippleDefault} presets={presets} gr={tp.gainReduction} playing={tp.playing} closeGap={settings.closeGaps} onCloseGap={(v) => void a.saveSettings({ ...settings, closeGaps: v })} onEdit={editSafe} onFx={onFx} />
          </div>
          <div className="statusbar glass">
            <span className="sb-item">{view.project.tracks.length} tracks · {view.project.clips.length} clips</span>
            {selection.length ? <span className="sb-item">{selection.length} selected</span> : null}
            {tp.output ? <span className="sb-item muted">Output: {tp.output.name} {tp.output.converting ? "(" + tp.output.sampleRate + " Hz, converted)" : ""}</span> : null}
            <span className="sb-fill" />
            <span className="privacy">Offline. No account, no tracking.</span>
          </div>
        </div>
      ) : (
        <div className="shell center">
          <div className="empty-hint glass">
            <div className="brand brand-lg"><span className="tek">Tek</span><span className="wave">Wave</span></div>
            <p>{isDesktop ? "Starting..." : "This is the TekWave window preview. Run the TekWave desktop app to record and edit audio."}</p>
          </div>
        </div>
      )}
      {modal === "settings" ? <SettingsModal initial={settings} onPreview={dialog.preview} onSave={a.saveSettings} onSaveAndClose={dialog.save} onClose={dialog.cancel} /> : null}
      {modal === "about" ? <AboutModal updateCheck={settings.updateCheck} onClose={() => setModal(null)} /> : null}
      {modal === "export" && view ? <ExportModal name={view.project.name} ffmpeg={ffmpeg} loop={loop} onClose={() => setModal(null)} onError={fail} onDone={(r) => { setModal(null); toast(exportSummary(r)); for (const s of r.skipped) toast(s, "warn"); }} /> : null}
      <Toasts items={toasts} onDismiss={(id) => setToasts((t) => t.filter((x) => x.id !== id))} />
    </div>
  );
}
