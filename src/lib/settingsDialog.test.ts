import { describe, expect, it } from "vitest";
import { DEFAULT_SETTINGS, resolveTheme } from "./theme";
import { settingsDialog } from "./settingsDialog";
import type { Settings } from "./types";

const ember: Settings = { ...DEFAULT_SETTINGS, theme: "ember" };
const jungle: Settings = { ...DEFAULT_SETTINGS, theme: "jungle" };

/** A window that remembers which look is painted and which settings are saved, like the app. */
function app(start: Settings, saveFails = false) {
  const state = { saved: start, painted: start, open: true, saves: 0 };
  const io = {
    apply: (s: Settings) => { state.painted = s; },
    save: async (s: Settings) => { if (saveFails) return null; state.saved = s; state.painted = s; state.saves++; return s; },
    saved: () => state.saved,
    close: () => { state.open = false; },
  };
  return { state, io };
}

describe("settings window exits", () => {
  it("Save keeps the new look: the first Jungle save used to flip back to Ember", async () => {
    const { state, io } = app(ember);
    const d = settingsDialog(io);
    d.preview(jungle);
    await d.save(jungle);
    expect(state.saved.theme).toBe("jungle");
    expect(state.painted.theme).toBe("jungle");
    expect(resolveTheme(state.painted).bg1).toBe(resolveTheme(jungle).bg1);
    expect(state.open).toBe(false);
  });

  it("saving twice in a row ends on the same look both times", async () => {
    const { state, io } = app(ember);
    for (let i = 0; i < 2; i++) {
      const d = settingsDialog(io);
      d.preview(jungle);
      await d.save(jungle);
      expect(state.painted.theme).toBe("jungle");
    }
  });

  it("Cancel puts the saved look back after a preview", async () => {
    const { state, io } = app(ember);
    const d = settingsDialog(io);
    d.preview(jungle);
    expect(state.painted.theme).toBe("jungle");
    d.cancel();
    expect(state.painted.theme).toBe("ember");
    expect(state.saved.theme).toBe("ember");
    expect(state.saves).toBe(0);
    expect(state.open).toBe(false);
  });

  it("Cancel after an earlier save goes back to the latest saved look, not the one from long ago", async () => {
    const { state, io } = app(ember);
    const first = settingsDialog(io);
    await first.save(jungle);
    const second = settingsDialog(io);
    second.preview(ember);
    second.cancel();
    expect(state.painted.theme).toBe("jungle");
  });

  it("a failed save puts the saved look back and closes without claiming it saved", async () => {
    const { state, io } = app(ember, true);
    const d = settingsDialog(io);
    d.preview(jungle);
    await d.save(jungle);
    expect(state.saved.theme).toBe("ember");
    expect(state.painted.theme).toBe("ember");
    expect(state.open).toBe(false);
  });
});
