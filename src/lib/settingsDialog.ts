import type { Settings } from "./types";

/** What the Settings window needs from the app. */
export interface SettingsIo {
  /** Paint a look on the window (no saving). */
  apply(s: Settings): void;
  /** Save to disk; returns what was saved, or null when saving failed. */
  save(s: Settings): Promise<Settings | null>;
  /** The settings in force right now (read fresh each time, never a copy from when the window opened). */
  saved(): Settings;
  close(): void;
}

/** The Settings window's exits, kept apart from the screen so they can be tested.
 * Save paints what was saved. Cancel (and Esc, and a failed save) paints the settings in force now,
 * which undoes any live preview. Closing after a good save must never repaint older settings. */
export function settingsDialog(io: SettingsIo) {
  const cancel = () => { io.apply(io.saved()); io.close(); };
  return {
    preview: (s: Settings) => io.apply(s),
    save: async (s: Settings) => {
      const done = await io.save(s);
      if (!done) return cancel();
      io.apply(done);
      io.close();
    },
    cancel,
  };
}
