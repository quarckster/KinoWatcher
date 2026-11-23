// A titled screen with optional tab chips and a paged grid of cards: the
// catalogue sections, Я смотрю, History and Bookmarks all use it.
// Like the Android app's RootActivity: focus starts on the first card, the
// next page loads as focus nears the end, and Back deep in the grid jumps to
// the top first.

import { clear, h, remove } from "../dom";
import { log } from "../log";
import { t } from "../i18n";
import type { Action } from "../nav/keys";
import { focus, focusFirstIn, resetTrack } from "../nav/focus";
import { chip, skeletonCards } from "../ui/components";
import { loadImages } from "../ui/lazy";
import { refocus, type Screen } from "../ui/router";
import { toast } from "../ui/toast";

export interface GridTab<T> {
  readonly title: string;
  load: (page: number) => Promise<{ items: T[]; pages: number }>;
}

/** What a key handler gets about the focused card. */
export interface CardContext<T> {
  item: T;
  card: HTMLElement;
  /** Remove the card (after deleting the item), moving focus to a neighbour. */
  remove: () => void;
  /** Reload the current tab from the first page. */
  reload: () => void;
}

export interface GridOptions<T> {
  title: string;
  tabs: GridTab<T>[];
  initialTab?: number;
  columns: number;
  /** Build a card for an item (the grid adds the focus / paging handlers). */
  card: (item: T) => HTMLElement;
  /** Extra cards before the items on the first page (e.g. "New folder"). */
  leading?: () => HTMLElement[];
  emptyText: string;
  /** Buttons at the top right of the header (e.g. Filter). */
  actions?: HTMLElement[];
  /** Footer hint (colour keys). */
  hint?: HTMLElement | null;
  /** Keys on a focused card (e.g. yellow = remove); return true when handled. */
  onCardKey?: (a: Action, ctx: CardContext<T>) => boolean;
  /** Reload when coming back to this screen (lists that change elsewhere). */
  reloadOnReturn?: boolean;
  cls?: string;
  wideSkeletons?: boolean;
}

export interface GridScreen extends Screen {
  reload: () => void;
}

export function gridScreen<T>(o: GridOptions<T>): GridScreen {
  let tabIdx = o.initialTab || 0;
  let page = 0;
  let pages = 1;
  let loading = false;
  let generation = 0;
  let itemCount = 0; // items shown (leading cards like "New folder" don't count)
  // All cards in order. Only those near the focused one are in the page; the
  // others are swapped for empty placeholders of the same size (YouTube TV
  // style virtual list), so a grid paged deep down stays cheap to lay out,
  // measure and paint, and far-away posters don't hold decoded images.
  let cards: HTMLElement[] = [];
  let center = 0;
  const WIN_BEFORE = o.columns * 3;
  const WIN_AFTER = o.columns * 5;

  const tabs = h("div.tabs", { "data-group": "" });
  const grid = h("div.grid" + (o.cls ? "." + o.cls + "-grid" : ""));
  const empty = h("div.status", { text: "" });
  const header = h("header.section-header", { "data-scroll-anchor": "", "data-scroll-top": "" }, h("h1.section-title", { text: o.title }), o.tabs.length > 1 ? tabs : null, o.actions ? h("div.section-actions", { "data-group": "" }, o.actions) : null);
  const track = h("div.track.page-track", { "data-scroll": "v", "data-line": "160" }, header, grid, empty);
  const el = h("div.screen.section" + (o.cls ? "." + o.cls : ""), null, h("div.page-viewport", null, track), o.hint || null);

  let touched = false;
  el.addEventListener("keydown", () => (touched = true));

  const renderTabs = () => {
    clear(tabs);
    o.tabs.forEach((tb, i) =>
      tabs.appendChild(
        chip(tb.title, () => {
          if (i === tabIdx) return;
          tabIdx = i;
          renderTabs();
          focus(tabs.children[i] as HTMLElement);
          restart();
        }, i === tabIdx),
      ),
    );
  };

  const addCard = (card: HTMLElement) => {
    card.addEventListener("focus", () => onCardFocus(card));
    cards.push(card);
    grid.appendChild(card);
  };

  /** Attach the cards within the window around `c`, detach the rest. */
  const setWindow = (c: number) => {
    center = c;
    const start = Math.max(0, c - WIN_BEFORE);
    const end = c + WIN_AFTER;
    const detach: HTMLElement[] = [];
    for (let i = 0; i < cards.length; i++) {
      const card = cards[i];
      const ph = (card as any)._ph as HTMLElement | undefined;
      if (i >= start && i <= end) {
        if (ph && ph.parentNode === grid) grid.replaceChild(card, ph);
        loadImages(card);
      } else if (card.parentNode === grid) detach.push(card);
    }
    // Measure first, then swap, so layout is read once.
    const heights = detach.map((card) => card.offsetHeight);
    detach.forEach((card, i) => {
      let ph = (card as any)._ph as HTMLElement | undefined;
      if (!ph) ph = (card as any)._ph = document.createElement("div");
      ph.className = card.className.replace(/\bfocusable\b/g, "") + " card-ph";
      ph.style.height = heights[i] + "px";
      grid.replaceChild(ph, card);
      // Let the browser drop the decoded image; loadImages() restores it.
      const imgs = card.querySelectorAll("img[src]");
      for (let k = 0; k < imgs.length; k++) {
        imgs[k].setAttribute("data-src", imgs[k].getAttribute("src") as string);
        imgs[k].removeAttribute("src");
      }
    });
  };

  const loadMore = () => {
    if (loading || page >= pages) return;
    loading = true;
    const gen = generation;
    const next = page + 1;
    const skeletons = page === 0 ? skeletonCards(o.columns * 2, o.wideSkeletons) : [];
    skeletons.forEach((s) => grid.appendChild(s));
    o.tabs[tabIdx]
      .load(next)
      .then((r) => {
        if (gen !== generation) return;
        skeletons.forEach((s) => remove(s));
        page = next;
        pages = r.pages || (r.items.length ? next + 1 : next);
        if (!r.items.length) pages = page;
        if (next === 1 && o.leading) o.leading().forEach(addCard);
        r.items.forEach((it) => {
          const card = o.card(it);
          (card as any)._item = it;
          addCard(card);
        });
        itemCount += r.items.length;
        setWindow(center);
        empty.textContent = itemCount ? "" : o.emptyText;
        const first = (cards[0] || null) as HTMLElement | null;
        if (next === 1 && first && (!touched || !el.contains(document.activeElement))) focus(first);
        else if (next === 1) refocus();
      })
      .catch((e) => {
        if (gen !== generation) return;
        skeletons.forEach((s) => remove(s));
        log(o.title + " page " + next + ": " + e, "err");
        toast(t("list_failed"), "error");
      })
      .then(() => {
        if (gen === generation) loading = false;
      });
  };

  // Load the next page when focus reaches the last two rows.
  const onCardFocus = (card: HTMLElement) => {
    const idx = cards.indexOf(card);
    if (idx < 0) return;
    if (idx !== center) setWindow(idx);
    if (idx >= cards.length - o.columns * 2) loadMore();
  };

  const restart = () => {
    generation++;
    loading = false;
    page = 0;
    pages = 1;
    itemCount = 0;
    cards = [];
    center = 0;
    clear(grid);
    resetTrack(track);
    loadMore();
  };

  const removeCard = (card: HTMLElement) => {
    const idx = cards.indexOf(card);
    if (idx < 0) return;
    cards.splice(idx, 1);
    remove(card);
    remove((card as any)._ph || null);
    itemCount = Math.max(0, itemCount - 1);
    if (!itemCount) empty.textContent = o.emptyText;
    const ni = Math.min(idx, cards.length - 1);
    if (ni >= 0) {
      setWindow(ni);
      focus(cards[ni]);
    } else focusFirstIn(el);
  };

  renderTabs();
  restart();

  return {
    el,
    reload: restart,
    onShow: (returning) => {
      if (returning && o.reloadOnReturn) {
        touched = false;
        restart();
      }
    },
    onKey: (a) => {
      const active = document.activeElement as HTMLElement | null;
      if (o.onCardKey && active && grid.contains(active) && (active as any)._item !== undefined) {
        if (o.onCardKey(a, { item: (active as any)._item, card: active, remove: () => removeCard(active), reload: restart })) return true;
      }
      // Back from deep in the grid: jump to the top first (Android RootActivity).
      if (a === "back" && active && grid.contains(active) && cards.indexOf(active) >= o.columns) {
        setWindow(0);
        focus(cards[0]);
        return true;
      }
      return false;
    },
  };
}

/** Footer hint like the episodes screen: "OK — …   [yellow] — …". */
export function keyHint(ok: string, yellow?: string): HTMLElement {
  return h(
    "div.footer-hint",
    null,
    h("span", { text: ok }),
    yellow ? h("span.key-yellow", { text: "" }) : null,
    yellow ? h("span", { text: yellow }) : null,
  );
}
