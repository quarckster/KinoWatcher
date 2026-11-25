// Shared building blocks styled after the Android TV app (docs/reference/android-app.md §5).

import { appendChildren, btn, clear, h } from "../dom";
import { bestQualityLabel, posterUrl, splitTitle } from "../api/items";
import { icon } from "./icons";
import { closeLayer, openLayer, type Layer } from "./router";
import { resetTrack } from "../nav/focus";
import { deferSrc, primeRow } from "./lazy";
import { t } from "../i18n";

/** Kinopoisk mark (from the kino.watch site's CSS mask). */
const KP_MARK =
  '<svg viewBox="0 0 215 215" aria-hidden="true"><path fill="currentColor" d="M215 121.415l-99.297-6.644 90.943 36.334a106.416 106.416 0 0 0 8.354-29.69zM194.608 171.609C174.933 197.942 143.441 215 107.948 215 48.33 215 0 166.871 0 107.5 0 48.13 48.33 0 107.948 0c35.559 0 67.102 17.122 86.77 43.539l-90.181 48.07L162.57 32.25h-32.169L90.892 86.862V32.25H64.77v150.5h26.123v-54.524l39.509 54.524h32.169l-56.526-57.493 88.564 46.352zM206.646 63.895l-90.308 36.076L215 93.583a106.396 106.396 0 0 0-8.354-29.688z"/></svg>';

function ratingPill(mark: Element, value: number): HTMLElement {
  const pill = h("span.rating-pill");
  pill.appendChild(mark);
  pill.appendChild(h("span", { text: value.toFixed(1) }));
  return pill;
}

/** Rating pills as on the site: kino.watch (thumbs up), Кинопоиск, IMDb. */
export function ratingPills(item: any): HTMLElement | null {
  const pills: HTMLElement[] = [];
  const pct = Number(item.rating_percentage);
  const own = pct > 0 ? pct / 10 : Number(item.rating);
  if (own > 0 && own <= 10) pills.push(ratingPill(icon("like", "icon mark-kw"), own));
  const kp = Number(item.kinopoisk_rating);
  if (kp > 0) {
    const m = h("span.mark-kp");
    m.innerHTML = KP_MARK;
    pills.push(ratingPill(m, kp));
  }
  const imdb = Number(item.imdb_rating);
  if (imdb > 0) pills.push(ratingPill(h("span.mark-imdb", { text: "IMDb" }), imdb));
  return pills.length ? h("span.ratings-row", null, pills) : null;
}

/** Flags as on the site: CC, AC3, quality (4K highlighted). */
function flags(item: any): HTMLElement | null {
  const out: HTMLElement[] = [];
  if (item.subtitles && item.subtitles !== "0") out.push(h("span.flag", { text: "CC" }));
  if (Number(item.ac3)) out.push(h("span.flag", { text: "AC3" }));
  const q = bestQualityLabel(item);
  if (q) out.push(h("span.flag" + (q === "4K" ? ".accent" : ""), { text: q }));
  return out.length ? h("span.flags", null, out) : null;
}

/**
 * Poster card like the kino.watch site's: 2:3 poster with flags on top and
 * rating pills at the bottom, title and original title underneath.
 */
/** `sub` replaces the line under the title (default: original title or year). */
export function posterCard(item: any, onClick: () => void, cls = "", sub?: string): HTMLElement {
  const img = h("img.poster", { alt: "" }) as HTMLImageElement;
  img.addEventListener("error", () => img.classList.add("broken"));
  deferSrc(img, posterUrl(item, "medium"));
  const [title, original] = splitTitle(item.title);
  return h(
    "button.focusable.card" + (cls ? "." + cls : ""),
    { onclick: onClick },
    h(
      "div.frame",
      null,
      img,
      flags(item),
      item.new ? h("span.badge.new", { text: "+" + item.new }) : null,
      ratingPills(item),
    ),
    h("div.card-title", { text: title }),
    h("div.card-sub", { text: sub !== undefined ? sub : original || (item.year ? String(item.year) : "") }),
  );
}

/** Wide 16:9 card with a progress bar ("Продолжить просмотр"). */
export function wideCard(image: string, title: string, sub: string, progress: number, onClick: () => void, cls = ""): HTMLElement {
  const img = h("img.thumb", { alt: "" }) as HTMLImageElement;
  img.addEventListener("error", () => img.classList.add("broken"));
  deferSrc(img, image);
  return h(
    "button.focusable.card.wide" + (cls ? "." + cls : ""),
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

/**
 * Text input dialog (the webOS on-screen keyboard opens on the field).
 * OK on the field or "Save" calls onSave with the trimmed text.
 */
export function promptDialog(title: string, value: string, onSave: (text: string) => void): void {
  let layer: Layer;
  const input = h("input.focusable.dialog-input", { type: "text", value, autocomplete: "off", spellcheck: "false" }) as HTMLInputElement;
  const submit = () => {
    const text = input.value.trim();
    if (!text) return;
    closeLayer(layer);
    onSave(text);
  };
  input.addEventListener("keydown", (e) => {
    if (e.keyCode === 13) {
      e.preventDefault();
      submit();
    }
  });
  const saveBtn = btn(t("save"), submit, "pill accent");
  const cancelBtn = btn(t("cancel"), () => closeLayer(layer), "pill");
  const el = h("div.layer.dialog-layer", null, h("div.dialog.wide", null, h("p.dialog-text", { text: title }), input, h("div.dialog-actions", null, cancelBtn, saveBtn)));
  layer = { el, initial: input };
  openLayer(layer);
}

/**
 * Side panel to pick several options (genres, countries): OK toggles the
 * tick, "Done" (or Back) applies the selection.
 */
export function pickMany<T>(title: string, options: Option<T>[], selected: T[], onDone: (values: T[]) => void): void {
  let layer: Layer;
  const chosen = options.map((o) => selected.indexOf(o.value) !== -1);
  const apply = () => onDone(options.filter((_, i) => chosen[i]).map((o) => o.value));
  const items = options.map((o, i) => {
    const mark = h("span.option-check");
    const b = btn(h("span.option-inner", null, mark, h("span.option-label", { text: o.label })), () => {
      chosen[i] = !chosen[i];
      paint(b, mark, i);
    }, "option multi");
    paint(b, mark, i);
    return b;
  });
  function paint(b: HTMLElement, mark: HTMLElement, i: number): void {
    b.classList.toggle("selected", chosen[i]);
    clear(mark);
    if (chosen[i]) mark.appendChild(icon("check", "icon"));
  }
  const done = btn(t("done"), () => closeLayer(layer), "option done-option");
  const list = h("div.track.panel-list", { "data-scroll": "v", "data-line": "300" }, items);
  const el = h(
    "div.layer.panel-layer.right",
    null,
    h("div.panel", null, h("h3.panel-title", { text: title }), done, h("div.panel-viewport", null, list)),
  );
  layer = { el, initial: items[0] || done, onClose: apply };
  openLayer(layer);
}

/** Yes/No confirmation dialog. */
/** A long text (e.g. an item's full description); UP/DOWN scroll it. */
export function textDialog(title: string, text: string): void {
  let layer: Layer;
  const body = h("div.dialog-scroll", null, h("p.dialog-text", { text }));
  const closeBtn = btn(t("close"), () => closeLayer(layer), "pill accent");
  const el = h(
    "div.layer.dialog-layer",
    null,
    h("div.dialog.wide.text-dialog", null, h("h2.dialog-title", { text: title }), body, h("div.dialog-actions", null, closeBtn)),
  );
  layer = {
    el,
    initial: closeBtn,
    onKey: (a) => {
      if (a !== "up" && a !== "down") return false;
      body.scrollTop += a === "down" ? 160 : -160;
      return true;
    },
  };
  openLayer(layer);
}

export function confirmDialog(text: string, yes: string, onYes: () => void): void {
  let layer: Layer;
  const yesBtn = btn(yes, () => {
    closeLayer(layer);
    onYes();
  }, "pill accent");
  const noBtn = btn(t("cancel"), () => closeLayer(layer), "pill");
  const el = h("div.layer.dialog-layer", null, h("div.dialog", null, h("p.dialog-text", { text }), h("div.dialog-actions", null, noBtn, yesBtn)));
  layer = { el, initial: noBtn };
  openLayer(layer);
}
