/** Keyboard shortcuts, as plain data so tests and the README stay in step. */
export type Action =
  | "play" | "record" | "loop" | "split" | "delete" | "rippleDelete" | "duplicate" | "zoomIn" | "zoomOut" | "fit" | "marker"
  | "undo" | "redo" | "save" | "saveAs" | "open" | "new" | "import" | "export" | "home" | "selectAll" | "deselect";

export const SHORTCUTS: { keys: string; action: Action; what: string }[] = [
  { keys: "Space", action: "play", what: "Play / pause" },
  { keys: "R", action: "record", what: "Record / stop recording" },
  { keys: "L", action: "loop", what: "Loop on / off" },
  { keys: "S", action: "split", what: "Split at the playhead" },
  { keys: "Del", action: "delete", what: "Delete selected clips" },
  { keys: "Shift+Del", action: "rippleDelete", what: "Delete and close the gap" },
  { keys: "Ctrl+D", action: "duplicate", what: "Duplicate selected clips" },
  { keys: "+", action: "zoomIn", what: "Zoom in" },
  { keys: "-", action: "zoomOut", what: "Zoom out" },
  { keys: "F", action: "fit", what: "Fit the whole project" },
  { keys: "M", action: "marker", what: "Add a marker" },
  { keys: "Ctrl+Z", action: "undo", what: "Undo" },
  { keys: "Ctrl+Y", action: "redo", what: "Redo (also Ctrl+Shift+Z)" },
  { keys: "Ctrl+S", action: "save", what: "Save" },
  { keys: "Ctrl+Shift+S", action: "saveAs", what: "Save as" },
  { keys: "Ctrl+O", action: "open", what: "Open project" },
  { keys: "Ctrl+N", action: "new", what: "New project" },
  { keys: "Ctrl+I", action: "import", what: "Import audio" },
  { keys: "Ctrl+E", action: "export", what: "Export mixdown" },
  { keys: "Home", action: "home", what: "Playhead to the start" },
  { keys: "Ctrl+A", action: "selectAll", what: "Select all clips" },
  { keys: "Esc", action: "deselect", what: "Clear the selection" },
];

export interface KeyLike { key: string; ctrlKey: boolean; metaKey: boolean; shiftKey: boolean; altKey: boolean; repeat?: boolean }

export function shortcutFor(e: KeyLike): Action | null {
  const ctrl = e.ctrlKey || e.metaKey;
  const k = e.key.length === 1 ? e.key.toLowerCase() : e.key;
  if (e.altKey) return null;
  if (ctrl) {
    if (k === "z") return e.shiftKey ? "redo" : "undo";
    if (k === "y") return "redo";
    if (k === "s") return e.shiftKey ? "saveAs" : "save";
    if (k === "o") return "open";
    if (k === "n") return "new";
    if (k === "i") return "import";
    if (k === "e") return "export";
    if (k === "d") return "duplicate";
    if (k === "a") return "selectAll";
    if (k === "=" || k === "+") return "zoomIn";
    if (k === "-") return "zoomOut";
    return null;
  }
  if (e.repeat && k !== "+" && k !== "-" && k !== "=") return null;
  switch (k) {
    case " ": return "play";
    case "r": return "record";
    case "l": return "loop";
    case "s": return "split";
    case "m": return "marker";
    case "f": return "fit";
    case "+": case "=": return "zoomIn";
    case "-": case "_": return "zoomOut";
    case "Delete": case "Backspace": return e.shiftKey ? "rippleDelete" : "delete";
    case "Home": return "home";
    case "Escape": return "deselect";
  }
  return null;
}
