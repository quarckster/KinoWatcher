// LG remote key codes (webOS) plus desktop equivalents for development.

export type Action =
  | "up" | "down" | "left" | "right" | "enter" | "back"
  | "play" | "pause" | "playpause" | "stop" | "ff" | "rw"
  | "red" | "green" | "yellow" | "blue";

const MAP: { [code: number]: Action } = {
  37: "left",
  38: "up",
  39: "right",
  40: "down",
  13: "enter",
  461: "back", // webOS Back
  27: "back", // desktop Escape
  415: "play",
  19: "pause",
  413: "stop",
  417: "ff",
  412: "rw",
  179: "playpause", // MediaPlayPause (some remotes / keyboards)
  32: "playpause", // Space (desktop)
  403: "red",
  404: "green",
  405: "yellow",
  406: "blue",
  // Desktop stand-ins for the colour keys: F1–F4.
  112: "red",
  113: "green",
  114: "yellow",
  115: "blue",
};

export function actionFor(e: KeyboardEvent): Action | null {
  const code = e.keyCode || e.which;
  const t = e.target as HTMLElement;
  const typing = !!t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA");
  if (code === 8) return typing ? null : "back"; // Backspace = Back on desktop
  if (code === 32 && typing) return null;
  return MAP[code] || null;
}

let lastCode = 0;
let lastAt = 0;
let repeats = 0;

/**
 * How many times this key has auto-repeated (0 = fresh press). Uses timing as
 * well as e.repeat, since not every remote/driver sets the latter.
 */
export function repeatCount(e: KeyboardEvent): number {
  const code = e.keyCode || e.which;
  const now = Date.now();
  if (code === lastCode && (e.repeat || now - lastAt < 250)) repeats++;
  else repeats = 0;
  lastCode = code;
  lastAt = now;
  return repeats;
}
