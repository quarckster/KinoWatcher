// Screen stack + layers (menus, pickers) + key dispatch.
//
// Key order: top layer → current screen → default handling (arrows move
// focus, Enter clicks, Back closes the layer / pops the screen / asks to exit).

import { remove } from "../dom";
import { actionFor, type Action } from "../nav/keys";
import { focus, focusFirstIn, initPointer, move, setScope } from "../nav/focus";
import { toggleLog } from "../log";
import { toast } from "./toast";
import { t } from "../i18n";

export interface Screen {
  el: HTMLElement;
  /** Return true when the key was handled. */
  onKey?: (a: Action, e: KeyboardEvent) => boolean;
  /** Called each time the screen becomes the top one (also after a pop). */
  onShow?: (returning: boolean) => void;
  onHide?: () => void;
  /** Called when the screen leaves the stack for good. */
  dispose?: () => void;
  /** LEFT at the left edge opens the side menu (default true). */
  menu?: boolean;
  /** Remembered focus while covered by another screen. */
  lastFocus?: HTMLElement | null;
}

export interface Layer {
  el: HTMLElement;
  onKey?: (a: Action, e: KeyboardEvent) => boolean;
  onClose?: () => void;
  /** Focus this element when opened (else the first focusable). */
  initial?: HTMLElement | null;
}

const app = document.getElementById("app") as HTMLElement;
const stack: Screen[] = [];
const layers: { layer: Layer; returnFocus: HTMLElement | null }[] = [];
let menuOpener: (() => void) | null = null;
let exitArmedAt = 0;

export function current(): Screen | null {
  return stack.length ? stack[stack.length - 1] : null;
}

function hideTop(): void {
  const top = current();
  if (!top) return;
  top.lastFocus = document.activeElement as HTMLElement | null;
  if (top.onHide) top.onHide();
  remove(top.el);
}

function showTop(returning: boolean): void {
  const top = current();
  if (!top) return;
  app.appendChild(top.el);
  setScope(top.el);
  if (top.onShow) top.onShow(returning);
  // onShow may have placed focus itself (e.g. after re-rendering a list).
  if (!top.el.contains(document.activeElement)) restoreFocus(top);
}

function restoreFocus(s: Screen): void {
  const f = s.lastFocus;
  if (f && s.el.contains(f) && f.offsetParent !== null) focus(f);
  else focusFirstIn(s.el);
}

/** Re-focus the current screen (after it rendered asynchronously). */
export function refocus(): void {
  const top = current();
  if (!top || layers.length) return;
  if (!top.el.contains(document.activeElement)) restoreFocus(top);
}

export function push(s: Screen): void {
  closeAllLayers();
  hideTop();
  stack.push(s);
  showTop(false);
}

/** Replace the top screen. */
export function replace(s: Screen): void {
  closeAllLayers();
  const old = stack.pop();
  if (old) {
    if (old.onHide) old.onHide();
    remove(old.el);
    if (old.dispose) old.dispose();
  }
  stack.push(s);
  showTop(false);
}

/** Clear the stack and show `s`. */
export function reset(s: Screen): void {
  closeAllLayers();
  while (stack.length) {
    const old = stack.pop() as Screen;
    if (old.onHide) old.onHide();
    remove(old.el);
    if (old.dispose) old.dispose();
  }
  stack.push(s);
  showTop(false);
}

export function pop(): void {
  if (stack.length < 2) return;
  closeAllLayers();
  const old = stack.pop() as Screen;
  if (old.onHide) old.onHide();
  remove(old.el);
  if (old.dispose) old.dispose();
  showTop(true);
}

// ---- layers -------------------------------------------------------------------

export function openLayer(layer: Layer): void {
  layers.push({ layer, returnFocus: document.activeElement as HTMLElement | null });
  document.body.appendChild(layer.el);
  setScope(layer.el);
  if (layer.initial) focus(layer.initial);
  else focusFirstIn(layer.el);
}

export function closeLayer(layer?: Layer): void {
  const idx = layer ? layers.map((l) => l.layer).indexOf(layer) : layers.length - 1;
  if (idx < 0) return;
  const entry = layers.splice(idx, 1)[0];
  remove(entry.layer.el);
  if (entry.layer.onClose) entry.layer.onClose();
  const below = layers.length ? layers[layers.length - 1].layer.el : current() ? (current() as Screen).el : document.body;
  setScope(below);
  if (entry.returnFocus && below.contains(entry.returnFocus)) focus(entry.returnFocus);
  else focusFirstIn(below);
}

export function closeAllLayers(): void {
  while (layers.length) closeLayer();
}

export function hasLayer(): boolean {
  return layers.length > 0;
}

/** Register the side-menu opener (screens/menu.ts). */
export function setMenuOpener(fn: () => void): void {
  menuOpener = fn;
}

// ---- keys -----------------------------------------------------------------------

function exitApp(): void {
  const now = Date.now();
  if (now - exitArmedAt < 2000) {
    window.close();
    return;
  }
  exitArmedAt = now;
  toast(t("press_back_again"));
}

// ---- held direction keys ------------------------------------------------------

let moveBusy = false;
let lastArrowCode = 0;
let lastArrowAt = 0;
let holdTimer = 0;

/** Auto-repeat of a direction key (e.repeat isn't set by every remote driver). */
function isHeld(e: KeyboardEvent): boolean {
  const now = Date.now();
  const code = e.keyCode || e.which;
  const held = e.repeat || (code === lastArrowCode && now - lastArrowAt < 150);
  lastArrowCode = code;
  lastArrowAt = now;
  return held;
}

/** While a key is held, tracks follow focus without easing (theme.css .nav-hold). */
function holdOn(): void {
  document.body.classList.add("nav-hold");
  clearTimeout(holdTimer);
  holdTimer = window.setTimeout(holdOff, 250);
}

function holdOff(): void {
  clearTimeout(holdTimer);
  document.body.classList.remove("nav-hold");
}

function handleKey(e: KeyboardEvent): void {
  const a = actionFor(e);
  if (!a) return;
  const active = document.activeElement as HTMLElement | null;
  const typing = !!active && active.tagName === "INPUT";

  const top = layers.length ? layers[layers.length - 1].layer : null;
  const screen = current();
  if (top) {
    if (top.onKey && top.onKey(a, e)) return e.preventDefault();
  } else if (screen && screen.onKey && screen.onKey(a, e)) {
    return e.preventDefault();
  }

  switch (a) {
    case "up":
    case "down":
    case "left":
    case "right": {
      if (typing && (a === "left" || a === "right")) return;
      const held = isHeld(e);
      if (held) holdOn();
      // One move per rendered frame (YouTube TV: one action per keydown).
      // Without this, auto-repeat queues moves faster than the TV can draw
      // them and focus keeps running after the key is released.
      if (moveBusy && held) break;
      moveBusy = true;
      requestAnimationFrame(() => requestAnimationFrame(() => (moveBusy = false)));
      const moved = move(a);
      // LEFT at the left edge opens the menu, but not while holding LEFT to
      // run back along a row.
      if (!moved && !held && a === "left" && !top && screen && screen.menu !== false && menuOpener) menuOpener();
      break;
    }
    case "enter":
      if (typing || !active || !active.classList.contains("focusable")) return;
      active.click();
      break;
    case "back":
      if (top) closeLayer();
      else if (stack.length > 1) pop();
      else exitApp();
      break;
    case "blue":
      toggleLog();
      break;
    default:
      return;
  }
  e.preventDefault();
}

// ---- Magic Remote wheel ---------------------------------------------------------

let wheelAcc = 0;
let wheelAt = 0;
const WHEEL_STEP = 50; // delta per move; a wheel notch is ~100 on webOS, touchpads send many small ones

/** Send a synthetic arrow keydown, so the wheel behaves exactly like UP/DOWN. */
function pressArrow(code: number): void {
  const e = document.createEvent("Event") as KeyboardEvent;
  e.initEvent("keydown", true, true);
  Object.defineProperty(e, "keyCode", { get: () => code });
  Object.defineProperty(e, "which", { get: () => code });
  ((document.activeElement as HTMLElement | null) || document.body).dispatchEvent(e);
}

/** Wheel = UP/DOWN (focus moves and the page follows, as in YouTube on webOS). */
function handleWheel(e: WheelEvent): void {
  e.preventDefault();
  const now = Date.now();
  if (now - wheelAt > 300) wheelAcc = 0;
  wheelAt = now;
  const d = Math.abs(e.deltaY) >= Math.abs(e.deltaX) ? e.deltaY : 0;
  // deltaMode 1 = lines (some drivers): scale to pixels.
  wheelAcc += e.deltaMode === 1 ? d * 40 : d;
  // One move per event at most: a fast spin can't queue a burst of moves.
  if (Math.abs(wheelAcc) >= WHEEL_STEP) {
    pressArrow(wheelAcc > 0 ? 40 : 38);
    wheelAcc = 0;
  }
}

export function initRouter(): void {
  document.addEventListener("keydown", handleKey);
  document.addEventListener("wheel", handleWheel, { passive: false } as any);
  document.addEventListener("keyup", () => {
    lastArrowCode = 0;
    holdOff();
  });
  initPointer();
}
