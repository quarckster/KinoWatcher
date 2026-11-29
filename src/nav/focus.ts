// Spatial navigation for the remote's arrow keys, plus the Magic Remote pointer.
//
// - Targets: elements with class "focusable" inside the current scope.
// - Groups: an element with [data-group] remembers its last focused child.
//   Entering the group from outside returns to that child (rows keep their
//   position).
// - Scrolling: an element with [data-scroll="h"|"v"] is a "track" inside an
//   overflow:hidden viewport (its parent). Focus moves the track with a CSS
//   transform so the focused element stays visible.

import { primeAround } from "../ui/lazy";

type Dir = "up" | "down" | "left" | "right";

let scope: HTMLElement = document.body;

interface Grouped extends HTMLElement {
  _last?: HTMLElement;
}

export function setScope(el: HTMLElement): void {
  scope = el;
}

function visible(n: HTMLElement): boolean {
  return n.offsetParent !== null && !(n as any).disabled;
}

export function candidates(root: HTMLElement): HTMLElement[] {
  const nodes = root.querySelectorAll<HTMLElement>(".focusable");
  const out: HTMLElement[] = [];
  for (let i = 0; i < nodes.length; i++) if (visible(nodes[i])) out.push(nodes[i]);
  return out;
}

/**
 * For a vertical list that wraps around: on up from its first item focus the
 * last, on down from its last item the first. True when it moved focus.
 */
export function wrapAround(list: HTMLElement, dir: string): boolean {
  if (dir !== "up" && dir !== "down") return false;
  const items = candidates(list);
  if (items.length < 2) return false;
  const active = document.activeElement;
  if (dir === "up" && active === items[0]) return focus(items[items.length - 1]), true;
  if (dir === "down" && active === items[items.length - 1]) return focus(items[0]), true;
  return false;
}

export function focusFirstIn(el: HTMLElement): boolean {
  const pref = el.querySelector<HTMLElement>(".focusable[data-autofocus]");
  if (pref && visible(pref)) return focus(pref), true;
  const first = candidates(el)[0];
  if (first) focus(first);
  return !!first;
}

/** Focus `el`, remember it in its groups and scroll it into view. */
export function focus(el: HTMLElement, scroll = true): void {
  el.focus();
  let p = el.parentElement;
  while (p) {
    if (p.hasAttribute("data-group")) (p as Grouped)._last = el;
    p = p.parentElement;
  }
  if (scroll) reveal(el);
  else undoNativeScroll(el);
  primeAround(el);
}

/** el.focus() scrolls overflow:hidden ancestors natively; we scroll with transforms instead. */
function undoNativeScroll(el: HTMLElement): void {
  let p = el.parentElement;
  while (p && p !== document.body) {
    if (p.scrollTop) p.scrollTop = 0;
    if (p.scrollLeft) p.scrollLeft = 0;
    p = p.parentElement;
  }
}

/** Offset of `el` relative to `ancestor` (layout coordinates, ignoring transforms). */
function offsetWithin(el: HTMLElement, ancestor: HTMLElement): { x: number; y: number } {
  let x = 0;
  let y = 0;
  let n: HTMLElement | null = el;
  while (n && n !== ancestor) {
    x += n.offsetLeft;
    y += n.offsetTop;
    n = n.offsetParent as HTMLElement | null;
  }
  return { x, y };
}

export function reveal(el: HTMLElement): void {
  undoNativeScroll(el);
  let p = el.parentElement;
  while (p) {
    const dir = p.getAttribute("data-scroll");
    if (dir) scrollTrack(p, el, dir === "h");
    p = p.parentElement;
  }
}

function scrollTrack(track: HTMLElement, el: HTMLElement, horizontal: boolean): void {
  const viewport = track.parentElement as HTMLElement;
  const off = offsetWithin(el, track);
  let target: number;
  if (horizontal) {
    const vw = viewport.clientWidth;
    const max = Math.max(0, track.scrollWidth - vw);
    const cur = (track as any)._pos || 0;
    const pad = Number(track.getAttribute("data-pad")) || 96;
    target = cur;
    if (off.x - cur < pad) target = off.x - pad;
    else if (off.x + el.offsetWidth - cur > vw - pad) target = off.x + el.offsetWidth - vw + pad;
    target = Math.max(0, Math.min(max, target));
  } else {
    // Vertical: keep the focused element's top at a fixed line,
    // unless that would scroll past either end.
    const vh = viewport.clientHeight;
    const max = Math.max(0, track.scrollHeight - vh);
    const line = Number(track.getAttribute("data-line")) || Math.round(vh * 0.22);
    const anchor = el.closest("[data-scroll-anchor]") as HTMLElement | null;
    const top = anchor && track.contains(anchor) ? offsetWithin(anchor, track).y : off.y;
    target = Math.max(0, Math.min(max, top - line));
    if (el.hasAttribute("data-scroll-top") || (anchor && anchor.hasAttribute("data-scroll-top"))) target = 0;
  }
  if (target !== (track as any)._pos) {
    (track as any)._pos = target;
    track.style.transform = horizontal ? "translate3d(" + -target + "px,0,0)" : "translate3d(0," + -target + "px,0)";
  }
}

/** Reset a track to its start (e.g. after its contents were replaced). */
export function resetTrack(track: HTMLElement): void {
  (track as any)._pos = 0;
  // Jump, don't slide back (e.g. a row reloaded while scrolled).
  track.classList.add("no-anim");
  track.style.transform = "";
  void track.offsetWidth; // commit the un-animated position
  track.classList.remove("no-anim");
}

/**
 * Fast path for LEFT/RIGHT inside a horizontal row: the neighbouring card,
 * without measuring every focusable on the screen. Returns null when the
 * geometric search should decide instead.
 */
function siblingInRow(cur: HTMLElement, dir: Dir): HTMLElement | null | false {
  if (dir !== "left" && dir !== "right") return null;
  const track = cur.parentElement;
  if (!track || track.getAttribute("data-scroll") !== "h") return null;
  let n = (dir === "left" ? cur.previousElementSibling : cur.nextElementSibling) as HTMLElement | null;
  while (n && !(n.classList.contains("focusable") && visible(n))) {
    n = (dir === "left" ? n.previousElementSibling : n.nextElementSibling) as HTMLElement | null;
  }
  return n || false; // false = end of the row: nothing further that way
}

function groupOf(el: HTMLElement, root: HTMLElement): Grouped | null {
  let p = el.parentElement;
  while (p && p !== root) {
    if (p.hasAttribute("data-group")) return p as Grouped;
    p = p.parentElement;
  }
  return null;
}

/** Move focus in `dir`. Returns false when there's nothing that way. */
export function move(dir: Dir): boolean {
  const active = document.activeElement as HTMLElement | null;
  if (active && active !== document.body && scope.contains(active)) {
    const sib = siblingInRow(active, dir);
    if (sib === false) return false;
    if (sib) {
      focus(sib);
      return true;
    }
  }
  const all = candidates(scope);
  if (!all.length) return false;
  const cur = document.activeElement as HTMLElement | null;
  if (!cur || all.indexOf(cur) === -1) {
    focusFirstIn(scope);
    return true;
  }
  const r = cur.getBoundingClientRect();
  const cx = r.left + r.width / 2;
  const cy = r.top + r.height / 2;

  let best: HTMLElement | null = null;
  let bestScore = Infinity;
  for (let i = 0; i < all.length; i++) {
    const el = all[i];
    if (el === cur) continue;
    const o = el.getBoundingClientRect();
    const ox = o.left + o.width / 2;
    const oy = o.top + o.height / 2;
    let primary: number;
    let ortho: number;
    // Left/right only move within the same line (vertical overlap): no
    // diagonal jumps into the next row. Failing to move left is what opens
    // the side menu.
    const vOverlap = Math.min(o.bottom, r.bottom) - Math.max(o.top, r.top);
    switch (dir) {
      // The target must also start beyond our centre: a wide element that
      // overlaps us (e.g. text running over a button row) is not "beside" us.
      case "left":
        if (!(ox < cx && o.left < r.left - 1 && o.right <= cx) || vOverlap <= 0) continue;
        primary = r.left - o.right;
        ortho = Math.abs(cy - oy) * 0.1;
        break;
      case "right":
        if (!(ox > cx && o.right > r.right + 1 && o.left >= cx) || vOverlap <= 0) continue;
        primary = o.left - r.right;
        ortho = Math.abs(cy - oy) * 0.1;
        break;
      case "up":
        if (!(oy < cy && o.top < r.top - 1)) continue;
        primary = r.top - o.bottom;
        ortho = Math.abs(cx - ox);
        break;
      default:
        if (!(oy > cy && o.bottom > r.bottom + 1)) continue;
        primary = o.top - r.bottom;
        ortho = Math.abs(cx - ox);
    }
    const score = Math.max(primary, 0) * 2 + ortho;
    if (score < bestScore) {
      bestScore = score;
      best = el;
    }
  }
  if (!best) return false;

  // Entering a group from outside: go back to where we were in it.
  const g = groupOf(best, scope);
  if (g && g !== groupOf(cur, scope) && g._last && g.contains(g._last) && visible(g._last)) best = g._last;
  focus(best);
  return true;
}

// ---- Magic Remote pointer -------------------------------------------------------

let pointerActive = false;
let lastX = -1;
let lastY = -1;

export function initPointer(): void {
  // Follow the pointer only when it really moves. Chromium also fires
  // mouseover (and same-position mousemoves) when content slides under a
  // resting cursor, e.g. while a row scrolls after a key press; following
  // those made DOWN land on a second card that happened to pass under the
  // cursor ("two moves, the second one to the right").
  document.addEventListener("mousemove", (e) => {
    if (e.clientX === lastX && e.clientY === lastY) return;
    lastX = e.clientX;
    lastY = e.clientY;
    const target = e.target as HTMLElement;
    const t = target && target.closest ? (target.closest(".focusable") as HTMLElement | null) : null;
    if (t && scope.contains(t) && document.activeElement !== t) {
      pointerActive = true;
      focus(t, false);
    }
  });
  // webOS: the pointer hides when an arrow key is pressed; reveal focus again.
  document.addEventListener("keydown", () => {
    if (pointerActive && document.activeElement && document.activeElement !== document.body) {
      pointerActive = false;
      reveal(document.activeElement as HTMLElement);
    }
  }, true);
}
