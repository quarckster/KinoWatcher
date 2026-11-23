// Shared building blocks styled after the Android TV app (docs/reference/android-app.md §5).

import { appendChildren, btn, clear, h } from "../dom";
import { bestQualityLabel, posterUrl, splitTitle } from "../api/items";
import { icon } from "./icons";
import { closeLayer, openLayer, type Layer } from "./router";
import { resetTrack } from "../nav/focus";
import { deferSrc, primeRow } from "./lazy";

/** Poster card: 2:3 poster with badges, title and year below. */
export function posterCard(item: any, onClick: () => void, cls = ""): HTMLElement {
  const img = h("img.poster", { alt: "" }) as HTMLImageElement;
  img.addEventListener("error", () => img.classList.add("broken"));
  deferSrc(img, posterUrl(item, "medium"));
  const badges: HTMLElement[] = [];
  const q = bestQualityLabel(item);
  if (q) badges.push(h("span.badge.quality", { text: q }));
  if (item.new) badges.push(h("span.badge.new", { text: "+" + item.new }));
  const [title] = splitTitle(item.title);
  return h(
    "button.focusable.card" + (cls ? "." + cls : ""),
    { onclick: onClick },
    h("div.frame", null, img, badges),
    h("div.card-title", { text: title }),
    h("div.card-sub", { text: [item.year, item.type === "serial" && item.total ? item.watched + "/" + item.total : ""].filter(Boolean).join(" · ") }),
  );
}

/** Wide 16:9 card with a progress bar ("Продолжить просмотр"). */
export function wideCard(image: string, title: string, sub: string, progress: number, onClick: () => void): HTMLElement {
  const img = h("img.thumb", { alt: "" }) as HTMLImageElement;
  img.addEventListener("error", () => img.classList.add("broken"));
  deferSrc(img, image);
  return h(
    "button.focusable.card.wide",
    { onclick: onClick },
    h(
      "div.frame",
      null,
      img,
      progress > 0 ? h("div.progress", null, h("div.bar", { style: { width: Math.min(100, Math.round(progress * 100)) + "%" } })) : null,
    ),
    h("div.card-title", { text: title }),
    h("div.card-sub", { text: sub }),
  );
}

/** A titled horizontal row. Returns the row and its track (append cards there). */
export function row(title: string): { el: HTMLElement; track: HTMLElement } {
  const track = h("div.track.row-track", { "data-scroll": "h", "data-group": "" });
  const el = h("section.row", { "data-scroll-anchor": "" }, h("h2.row-title", { text: title }), h("div.row-viewport", null, track));
  return { el, track };
}

export function fillRow(track: HTMLElement, cards: HTMLElement[]): void {
  clear(track);
  resetTrack(track);
  appendChildren(track, cards);
  primeRow(track, 0, 9); // what's on screen plus a little; the rest follows focus
}

/** Placeholder cards shown while a row loads. */
export function skeletonCards(n: number, wide = false): HTMLElement[] {
  const out: HTMLElement[] = [];
  for (let i = 0; i < n; i++) out.push(h("div.card.skeleton" + (wide ? ".wide" : ""), null, h("div.frame")));
  return out;
}

/** Pill button (Widget.Tv.Button). */
export function pill(label: string, onClick: () => void, iconName?: string, cls = ""): HTMLElement {
  const b = btn(iconName ? h("span.pill-inner", null, icon(iconName), h("span", { text: label })) : label, onClick, "pill" + (cls ? " " + cls : ""));
  return b;
}

/** Round icon button with a hint label shown under the action row. */
export function iconButton(iconName: string, hint: string, onClick: () => void, cls = ""): HTMLElement {
  const b = btn(icon(iconName), onClick, "icon-btn" + (cls ? " " + cls : ""));
  b.setAttribute("data-hint", hint);
  b.setAttribute("aria-label", hint);
  return b;
}

export function chip(label: string, onClick: () => void, selected = false): HTMLElement {
  return btn(label, onClick, "chip" + (selected ? " selected" : ""));
}

export interface Option<T> {
  label: string;
  sub?: string;
  value: T;
}

/**
 * A side panel with a list of options (audio track, subtitles, quality…).
 * Calls `onPick` and closes; Back closes without picking.
 */
export function pickOption<T>(title: string, options: Option<T>[], selected: number, onPick: (value: T, index: number) => void, side: "right" | "left" = "right"): void {
  let layer: Layer;
  const items = options.map((o, i) =>
    btn(
      h("span.option-inner", null, h("span.option-label", { text: o.label }), o.sub ? h("span.option-sub", { text: o.sub }) : null, i === selected ? icon("check", "icon check") : null),
      () => {
        closeLayer(layer);
        onPick(o.value, i);
      },
      "option" + (i === selected ? " selected" : ""),
    ),
  );
  const list = h("div.track.panel-list", { "data-scroll": "v", "data-line": "300" }, items);
  const el = h("div.layer.panel-layer." + side, null, h("div.panel", null, h("h3.panel-title", { text: title }), h("div.panel-viewport", null, list)));
  layer = { el, initial: items[selected] || items[0] };
  openLayer(layer);
}

/** Yes/No confirmation dialog. */
export function confirmDialog(text: string, yes: string, onYes: () => void): void {
  let layer: Layer;
  const yesBtn = btn(yes, () => {
    closeLayer(layer);
    onYes();
  }, "pill accent");
  const noBtn = btn("Отмена", () => closeLayer(layer), "pill");
  const el = h("div.layer.dialog-layer", null, h("div.dialog", null, h("p.dialog-text", { text }), h("div.dialog-actions", null, noBtn, yesBtn)));
  layer = { el, initial: noBtn };
  openLayer(layer);
}
